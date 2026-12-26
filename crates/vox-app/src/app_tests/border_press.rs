//! パネルの境界を押したときに、境界の操作だけを始める画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-25-f183-panel-border-press.md` の検証項目 B1〜B10)。
//!
//! 期待値は literal。 距離は、境界の線からパネルの内側へ測る。 場面は、既定のペインの大きさ (トラック一覧 200 px、
//! 右ペイン 280 px、上段 456 px、下段 423 px)、20 秒のトラック 3 本、表示幅 1000 px、拡大率 100 px/秒、表示開始 2 秒。

use std::collections::BTreeSet;

use egui::accesskit::Role;
use egui::{CursorIcon, Key, Vec2, pos2};
use vox_core::{NoteId, TrackId};

use super::*;
use crate::guide::GuideStage;
use crate::layout_memory::PaneSizes;
use crate::lower_pane::LowerTab;
use crate::side_pane::SidePaneMode;

use Gesture::{
    Click, ClickInOneFrame, Drag, MovelessRelease, OneFrameDrag, OneFrameDragThenRelease,
};

/// 押し方と動かし方。 動かす量は、押した位置からの px。
#[derive(Debug, Clone, Copy)]
enum Gesture {
    /// 押すと離すが別のフレーム。
    Click,
    /// 押すと離すが 1 フレーム。
    ClickInOneFrame,
    /// 押す・動かす・離すが別のフレーム。
    Drag(Vec2),
    /// 押す・動かす・離すが 1 フレーム。
    OneFrameDrag(Vec2),
    /// 押すと動かすが 1 フレームで、離すのは後のフレーム。
    OneFrameDragThenRelease(Vec2),
    /// 押すと、離れた位置で離すが 1 フレーム (間の動きのイベントがない)。
    MovelessRelease(Vec2),
}

impl Gesture {
    fn delta(self) -> Vec2 {
        match self {
            Click | ClickInOneFrame => Vec2::ZERO,
            Drag(delta)
            | OneFrameDrag(delta)
            | OneFrameDragThenRelease(delta)
            | MovelessRelease(delta) => delta,
        }
    }
}

/// 3 通り (クリック、フレームの分かれたドラッグ、1 フレームに収まるドラッグ) の、`deltas` の動きの組。
fn gestures(deltas: &[Vec2]) -> Vec<Gesture> {
    let mut all = vec![Click, ClickInOneFrame];
    for &delta in deltas {
        all.extend([
            Drag(delta),
            OneFrameDrag(delta),
            OneFrameDragThenRelease(delta),
        ]);
    }
    all
}

/// 境界の操作で変わらないはずの値。 ペインの大きさは含まない。
#[derive(Debug, Clone, PartialEq)]
struct Untouched {
    playhead: Seconds,
    selection: Option<(Seconds, Seconds)>,
    loop_range: Option<(Seconds, Seconds)>,
    selected_track: Option<TrackId>,
    selected_notes: BTreeSet<NoteId>,
    offsets: Vec<i64>,
    view_start: Seconds,
    pixels_per_second: f64,
    vertical_scroll: f64,
    history: usize,
    looping: bool,
    playing: bool,
    lower_tab: LowerTab,
    side_pane_mode: SidePaneMode,
    guide_stage: GuideStage,
    focused: Option<egui::Id>,
    snap_to_semitone: bool,
    snap_to_beat: bool,
    draw_curve: bool,
    edit_onsets: bool,
    correction_percent: u8,
}

/// 3 トラックの場面。 表示開始 2 秒、再生位置 5 秒、範囲選択 3〜4 秒、ループ範囲 6〜7 秒、選んだトラックは 1 本目。
fn border_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::new(label);
    fixture.load_long_tracks(3);
    fixture.calibrate_default(Some(1000.0));
    let lane = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(lane);
    fixture.lines(2.0, SHIFT);
    fixture.click_row(0);
    let at = fixture.ruler_pos(300.0);
    fixture.click_at(at);
    let (from, to) = (fixture.ruler_pos(100.0), fixture.ruler_pos(200.0));
    fixture.drag(from, to);
    assert!(
        fixture
            .session_mut()
            .set_loop_range(Some((Seconds(6.0), Seconds(7.0))))
    );
    fixture.harness.run();

    assert_eq!(fixture.app().viewport().start_sec, Seconds(2.0));
    assert_eq!(fixture.app().playhead(), Seconds(5.0));
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(3.0), Seconds(4.0)))
    );
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(0)));
    fixture
}

impl Fixture {
    fn border_values(&self) -> Untouched {
        let app = self.app();
        let editor = app.vocal_editor();
        Untouched {
            playhead: app.playhead(),
            selection: app.selection(),
            loop_range: self.session().loop_range(),
            selected_track: app.selected_track(),
            selected_notes: app.selection_state().notes.ids().clone(),
            offsets: self
                .session()
                .document()
                .tracks()
                .iter()
                .map(|track| track.offset.0)
                .collect(),
            view_start: app.viewport().start_sec,
            pixels_per_second: app.viewport().pixels_per_second,
            vertical_scroll: app.vertical_scroll(),
            history: self.session().history_len(),
            looping: self.session().is_looping(),
            playing: self.session().is_playing(),
            lower_tab: app.lower_tab(),
            side_pane_mode: app.side_pane_mode(),
            guide_stage: app.guide_stage(),
            focused: self.harness.ctx.memory(|memory| memory.focused()),
            snap_to_semitone: editor.snap_to_semitone,
            snap_to_beat: editor.snap_to_beat,
            draw_curve: editor.draw_curve,
            edit_onsets: editor.edit_onsets,
            correction_percent: app.correction_percent(),
        }
    }

    /// `at` で、`gesture` の押し方と動かし方をして離し、落ち着くまで描く。
    fn perform(&mut self, at: Pos2, gesture: Gesture) {
        self.hover(at);
        let press = primary_button(at, true);
        let to = at + gesture.delta();
        match gesture {
            Click => {
                self.frame_with(vec![press]);
                self.frame_with(vec![primary_button(at, false)]);
            }
            ClickInOneFrame | MovelessRelease(_) => {
                self.frame_with(vec![press, primary_button(to, false)]);
            }
            Drag(_) => {
                self.frame_with(vec![press]);
                self.frame_with(vec![pointer_moved(to)]);
                self.frame_with(vec![primary_button(to, false)]);
            }
            OneFrameDrag(_) => {
                self.frame_with(vec![press, pointer_moved(to), primary_button(to, false)]);
            }
            OneFrameDragThenRelease(_) => {
                self.frame_with(vec![press, pointer_moved(to)]);
                self.harness.step();
                self.frame_with(vec![primary_button(to, false)]);
            }
        }
        self.harness.run();
    }

    /// ペインを既定の大きさに戻す。
    fn reset_panes(&mut self) {
        let state = self.harness.state_mut();
        state.set_preferred_upper_height(456.0);
        state.restore_panes(PaneSizes {
            upper_height: None,
            track_list_width: Some(200.0),
            side_pane_width: Some(280.0),
        });
        self.harness.run();
    }

    /// トラック一覧の境界の線の x (一覧の右端)。
    fn list_line(&self) -> f32 {
        must(self.app().layout().track_list, "track_list").right()
    }

    /// 右ペインの境界の線の x (右ペインの左端)。
    fn side_line(&self) -> f32 {
        must(self.app().layout().side_pane, "side_pane").left()
    }

    /// 上段と下段の境界の線の y (下段の上端)。
    fn lower_line(&self) -> f32 {
        must(self.app().layout().lower, "lower").top()
    }

    fn rect_of(&self, role: Role, label: &str) -> egui::Rect {
        let node = self.query_part(role, label);
        assert!(node.is_some(), "「{label}」が表示されている");
        node.map_or(egui::Rect::NOTHING, |node| node.rect())
    }

    fn zoom_rect(&self) -> egui::Rect {
        must(self.app().layout().zoom_buttons, "zoom_buttons")
    }

    /// 時間ルーラー、レーンの 2 行目、「＋」の高さ。
    fn heights(&self) -> [(&'static str, f32); 3] {
        [
            ("時間ルーラー", self.ruler_pos(0.0).y),
            ("レーンの 2 行目", self.lanes_pos(0.0, 120.0).y),
            ("「＋」", self.zoom_rect().center().y),
        ]
    }

    /// スクロールバーの溝の下、つまみの下、「＋」の下の x。
    fn lower_border_xs(&self) -> [(&'static str, f32); 3] {
        let bar = must(self.app().layout().scrollbar, "scrollbar");
        [
            ("溝の下", bar.left() + bar.width() * 0.9),
            ("つまみの下", bar.left() + bar.width() * 0.3),
            ("「＋」の下", self.zoom_rect().right() - 12.0),
        ]
    }
}

/// 境界の線からの距離 (px)。 線ちょうど、途中、内側の端ちょうど。
const OFFSETS: [f32; 3] = [0.0, 3.0, 6.0];

// ---- B1: トラック一覧の境界 ----

#[test]
fn b1_the_track_list_border_only_drags_the_border() {
    let mut fixture = border_scene("bp-b1");
    let before = fixture.border_values();
    let deltas = [
        vec2(10.0, 0.0),
        vec2(-10.0, 0.0),
        vec2(4.0, 0.0),
        vec2(-4.0, 0.0),
    ];
    let [ruler, row, _] = fixture.heights();
    for offset in OFFSETS {
        for (height, y) in [ruler, row] {
            for gesture in gestures(&deltas) {
                fixture.reset_panes();
                let at = pos2(fixture.list_line() - offset, y);
                fixture.perform(at, gesture);
                let what = format!("線から {offset} px、{height}、{gesture:?}");
                assert_eq!(fixture.border_values(), before, "{what}");
                assert_close(
                    fixture.app().track_list_width(),
                    200.0 + f64::from(gesture.delta().x),
                    &what,
                );
            }
        }
    }
}

// ---- B2: 右ペインの境界 ----

#[test]
fn b2_the_side_pane_border_only_drags_the_border() {
    let mut fixture = border_scene("bp-b2");
    let deltas = [
        vec2(10.0, 0.0),
        vec2(-10.0, 0.0),
        vec2(4.0, 0.0),
        vec2(-4.0, 0.0),
    ];
    for mode in ["ガイド", "詳細"] {
        if mode == "詳細" {
            fixture.click_button(mode);
        }
        let before = fixture.border_values();
        for offset in OFFSETS {
            for (height, y) in fixture.heights() {
                for gesture in gestures(&deltas) {
                    fixture.reset_panes();
                    let at = pos2(fixture.side_line() + offset, y);
                    fixture.perform(at, gesture);
                    let what = format!("{mode}、線から {offset} px、{height}、{gesture:?}");
                    assert_eq!(fixture.border_values(), before, "{what}");
                    assert_close(
                        fixture.app().side_pane_width(),
                        280.0 - f64::from(gesture.delta().x),
                        &what,
                    );
                }
            }
        }
    }
}

// ---- B3: 上段と下段の境界 ----

#[test]
fn b3_the_lower_border_only_drags_the_border() {
    let mut fixture = border_scene("bp-b3");
    let deltas = [
        vec2(0.0, 3.5),
        vec2(0.0, -3.5),
        vec2(0.0, 4.0),
        vec2(0.0, -4.0),
        vec2(0.0, 10.0),
        vec2(0.0, -10.0),
        vec2(4.0, 0.0),
        vec2(-4.0, 0.0),
        vec2(10.0, 0.0),
        vec2(-10.0, 0.0),
    ];
    let [groove, thumb, plus] = fixture.lower_border_xs();
    let vocal = fixture.button_rect("ボーカル編集").center().x;
    let mixer = fixture.button_rect("ミキサー").center().x;
    let columns = [
        (groove.0, groove.1, "ボーカル編集"),
        (thumb.0, thumb.1, "ボーカル編集"),
        (plus.0, plus.1, "ボーカル編集"),
        ("「ミキサー」の横の位置", mixer, "ボーカル編集"),
        // 押して切り替わることを見分けられるように、選んでいない側にする
        ("「ボーカル編集」の横の位置", vocal, "ミキサー"),
    ];
    for (column, x, tab) in columns {
        fixture.reset_panes();
        fixture.click_button(tab);
        let before = fixture.border_values();
        for offset in OFFSETS {
            for gesture in gestures(&deltas) {
                fixture.reset_panes();
                let at = pos2(x, fixture.lower_line() + offset);
                fixture.perform(at, gesture);
                let what = format!("線から {offset} px、{column}、{gesture:?}");
                assert_eq!(fixture.border_values(), before, "{what}");
                // 縦の動きが 4 px 以上なら高さが変わる。 横の動きと 4 px 未満では変わらない
                let moved = f64::from(gesture.delta().y);
                let lower = if moved.abs() >= 4.0 {
                    423.0 - moved
                } else {
                    423.0
                };
                assert_close(f64::from(fixture.app().lower_height()), lower, &what);
            }
        }
    }
}

// ---- B4: 「詳細」の部品と、境界の上端 ----

/// 音符を持つ歌ってみたボーカルの「詳細」。 音符を 2 つとも選んで、スライダーとボタンを有効にする。
fn detail_scene(label: &str) -> Fixture {
    let mut fixture = Fixture::vocal_fixture(label);
    fixture.click_row(0);
    fixture.click_button("詳細");
    fixture.harness.key_press_modifiers(CTRL, Key::A);
    fixture.harness.run();
    assert_eq!(fixture.app().selection_state().notes.ids().len(), 2);
    fixture
}

#[test]
fn b4_the_side_pane_border_does_not_reach_the_parts_of_the_detail_pane() {
    let mut fixture = detail_scene("bp-b4a");
    let before = fixture.border_values();
    let modulation = must(
        fixture.app().layout().modulation_slider.map(|s| s.rect),
        "modulation_slider",
    );
    let parts = [
        ("名前の欄", fixture.rect_of(Role::TextInput, "名前")),
        ("ミュート", fixture.rect_of(Role::CheckBox, "ミュート")),
        (
            "半音に合わせる",
            fixture.rect_of(Role::CheckBox, "半音に合わせる"),
        ),
        (
            "拍に合わせる",
            fixture.rect_of(Role::CheckBox, "拍に合わせる"),
        ),
        ("揺れのスライダー", modulation),
        (
            "カーブを描く",
            fixture.rect_of(Role::CheckBox, "カーブを描く"),
        ),
        (
            "発音位置を直す",
            fixture.rect_of(Role::CheckBox, "発音位置を直す"),
        ),
        ("補正率", fixture.rect_of(Role::Slider, "補正率")),
        (
            "選択中の音符を補正",
            fixture.rect_of(Role::Button, "選択中の音符を補正"),
        ),
    ];
    let deltas = [vec2(4.0, 0.0), vec2(-4.0, 0.0), vec2(10.0, 0.0)];
    for (part, rect) in parts {
        for offset in OFFSETS {
            for gesture in gestures(&deltas) {
                fixture.reset_panes();
                let at = pos2(fixture.side_line() + offset, rect.center().y);
                fixture.perform(at, gesture);
                let what = format!("線から {offset} px、{part}、{gesture:?}");
                assert_eq!(fixture.border_values(), before, "{what}");
            }
        }
    }
}

#[test]
fn b4_the_top_edge_of_the_borders_does_not_reach_the_toolbar_or_the_headings() {
    let mut fixture = border_scene("bp-b4b");
    fixture.click_button("詳細");
    let before = fixture.border_values();
    let deltas = [vec2(0.0, -4.0), vec2(0.0, 4.0)];
    let top = must(fixture.app().layout().upper, "upper").top();
    for offset in OFFSETS {
        for (border, x) in [
            ("トラック一覧", fixture.list_line() - offset),
            ("右ペイン", fixture.side_line() + offset),
        ] {
            for y in [top, top + 1.0] {
                for gesture in gestures(&deltas) {
                    fixture.perform(pos2(x, y), gesture);
                    let what = format!("{border}の線から {offset} px、y = {y}、{gesture:?}");
                    assert_eq!(fixture.border_values(), before, "{what}");
                }
            }
        }
    }
}

// ---- B5: どちらの操作かは、押した位置で決める ----

/// B5 の 1 組。 `border` は境界の上の位置、`part` は部品の上の位置。
struct Pair {
    name: &'static str,
    border: Pos2,
    part: Pos2,
}

/// B5 の押し方。 `from` で押して `to` で離す。
fn crossing(from: Pos2, to: Pos2) -> [Gesture; 4] {
    let delta = to - from;
    [
        OneFrameDrag(delta),
        OneFrameDragThenRelease(delta),
        Drag(delta),
        MovelessRelease(delta),
    ]
}

impl Fixture {
    /// `name` の組を、今の画面から求める。 「ループ再生」以外は、右ペインに「詳細」を出して使う。
    fn pair(&self, name: &'static str) -> Pair {
        let layout = self.app().layout();
        let (border, part) = match name {
            "行" => {
                let y = self.lanes_pos(0.0, 120.0).y;
                (
                    pos2(self.list_line() - 6.0, y),
                    pos2(self.list_line() - 7.0, y),
                )
            }
            "＋" => {
                let y = self.zoom_rect().center().y;
                (pos2(self.side_line(), y), pos2(self.side_line() - 1.0, y))
            }
            "下段の見出し" => {
                let x = self.button_rect("ミキサー").center().x;
                (
                    pos2(x, self.lower_line() + 6.0),
                    pos2(x, self.lower_line() + 7.0),
                )
            }
            "右ペインの見出し" => {
                let y = must(layout.side_pane_tabs, "side_pane_tabs").center().y;
                (
                    pos2(self.side_line() + 6.0, y),
                    pos2(self.side_line() + 7.0, y),
                )
            }
            "「詳細」の部品" => {
                let y = self.rect_of(Role::CheckBox, "ミュート").center().y;
                (
                    pos2(self.side_line() + 6.0, y),
                    pos2(self.side_line() + 9.0, y),
                )
            }
            _ => {
                let button = self.rect_of(Role::Button, "ループ再生");
                let x = self.list_line() - 3.0;
                assert!(
                    button.left() <= x && x <= button.right(),
                    "「ループ再生」{button:?} は x = {x} にある"
                );
                let top = must(layout.upper, "upper").top();
                (pos2(x, top), pos2(x, button.bottom()))
            }
        };
        Pair { name, border, part }
    }
}

const PARTS: [&str; 6] = [
    "行",
    "＋",
    "下段の見出し",
    "右ペインの見出し",
    "「詳細」の部品",
    "ツールバーのボタン",
];

/// B5 の場面に戻す。
fn restore_b5(fixture: &mut Fixture) {
    fixture.reset_panes();
    fixture.click_row(0);
    fixture.click_button("ボーカル編集");
    fixture.click_button("詳細");
}

#[test]
fn b5_a_press_on_the_border_and_a_release_on_a_part_does_not_press_the_part() {
    let mut fixture = border_scene("bp-b5a");
    for name in PARTS {
        restore_b5(&mut fixture);
        let pair = fixture.pair(name);
        for gesture in crossing(pair.border, pair.part) {
            restore_b5(&mut fixture);
            let before = fixture.border_values();
            fixture.perform(pair.border, gesture);
            assert_eq!(
                fixture.border_values(),
                before,
                "境界で押して{}の上で離す、{gesture:?}",
                pair.name
            );
        }
    }
}

#[test]
fn b5_a_press_on_a_part_and_a_release_on_the_border_presses_the_part() {
    let mut fixture = border_scene("bp-b5b");
    for name in PARTS {
        restore_b5(&mut fixture);
        let pair = fixture.pair(name);
        for gesture in crossing(pair.part, pair.border) {
            restore_b5(&mut fixture);
            let before = fixture.border_values();
            fixture.perform(pair.part, gesture);
            let after = fixture.border_values();
            let what = format!("{}を押して境界の上で離す、{gesture:?}", pair.name);
            match name {
                "行" => assert_eq!(after.selected_track, Some(fixture.track_id(1)), "{what}"),
                "＋" => assert!(
                    after.pixels_per_second > before.pixels_per_second,
                    "{what}: {} は {} より大きいはず",
                    after.pixels_per_second,
                    before.pixels_per_second
                ),
                "下段の見出し" => assert_eq!(after.lower_tab, LowerTab::MixerTab, "{what}"),
                "右ペインの見出し" => {
                    assert_eq!(after.side_pane_mode, SidePaneMode::Guide, "{what}")
                }
                "「詳細」の部品" => assert_eq!(after.history, before.history + 1, "{what}"),
                _ => assert_eq!(after.looping, !before.looping, "{what}"),
            }
        }
    }
}

#[test]
fn b5_a_press_on_the_border_and_a_release_in_the_margin_of_the_guide_does_not_press_it() {
    let mut fixture = border_scene("bp-b5c");
    let before = fixture.border_values();
    let label = format!("▸ {}", GuideStage::ALL[1].heading());
    let heading = fixture.button_rect(&label);
    let line = fixture.side_line();
    assert_close(f64::from(heading.left() - line), 14.0, "ガイドの部品の左端");
    let border = pos2(line + 6.0, heading.center().y);
    for release in [11.0, 12.0] {
        for gesture in crossing(border, pos2(line + release, border.y)) {
            fixture.reset_panes();
            fixture.perform(border, gesture);
            assert_eq!(
                fixture.border_values(),
                before,
                "線から {release} px で離す、{gesture:?}"
            );
        }
    }
}

/// 動かす量から押し方を作る。
type MakeGesture = fn(Vec2) -> Gesture;

/// 部品を押し、同じフレームで境界のすぐ手前 (境界の外で、5 px 以内) まで動いても、部品が押される。
#[test]
fn b5_a_part_pressed_and_moved_just_short_of_the_border_is_still_pressed() {
    let mut fixture = border_scene("bp-b5d");
    let short_of = |fixture: &mut Fixture, from: Pos2, to: Pos2, gesture: fn(Vec2) -> Gesture| {
        let before = fixture.border_values();
        fixture.perform(from, gesture(to - from));
        (before, fixture.border_values())
    };
    let gestures: [(&str, MakeGesture); 2] = [
        ("離すのが同じフレーム", OneFrameDrag),
        ("離すのが後のフレーム", OneFrameDragThenRelease),
    ];
    for (name, gesture) in gestures {
        // 「ループ再生」を下端の 1 px 上で押し、トラック一覧の境界の上端の手前まで動く
        for above in [0.1, 1.5, 1.9] {
            restore_b5(&mut fixture);
            let button = fixture.rect_of(Role::Button, "ループ再生");
            let x = fixture.list_line() - 3.0;
            let top = must(fixture.app().layout().upper, "upper").top();
            let from = pos2(x, button.bottom() - 1.0);
            let (before, after) = short_of(&mut fixture, from, pos2(x, top - above), gesture);
            let what = format!("境界の上端の {above} px 上、{name}");
            assert_eq!(after.looping, !before.looping, "{what}");
        }
        // 「ミュート」を右ペインの境界の線から 9 px で押し、境界の手前まで動く
        for offset in [6.1, 7.0, 7.9] {
            restore_b5(&mut fixture);
            let y = fixture.rect_of(Role::CheckBox, "ミュート").center().y;
            let line = fixture.side_line();
            let (before, after) = short_of(
                &mut fixture,
                pos2(line + 9.0, y),
                pos2(line + offset, y),
                gesture,
            );
            let what = format!("線から {offset} px、{name}");
            assert_eq!(after.history, before.history + 1, "{what}");
        }
    }
}

/// 右ペインの境界は、上端から下端までのどの高さで押しても、下や近くの部品に届かない。
#[test]
fn b4_no_height_of_the_side_pane_border_reaches_a_part() {
    let mut fixture = detail_scene("bp-b4c");
    for mode in ["詳細", "ガイド"] {
        fixture.click_button(mode);
        let before = fixture.border_values();
        let pane = must(fixture.app().layout().side_pane, "side_pane");
        let mut y = pane.top();
        while y <= pane.bottom() {
            for offset in OFFSETS {
                let at = pos2(fixture.side_line() + offset, y);
                fixture.perform(at, Click);
                assert_eq!(
                    fixture.border_values(),
                    before,
                    "{mode}、線から {offset} px、y = {y}"
                );
            }
            y += 5.0;
        }
    }
}

// ---- 送ったイベント、浮いたメニュー ----

/// 1 フレームに収まった押し・動き・離しは、新しい入力がなくても次の描画で届き、境界の押しが終わる。
#[test]
fn the_deferred_events_are_delivered_without_new_input() {
    let mut fixture = border_scene("bp-deferred");
    let at = pos2(fixture.list_line(), fixture.ruler_pos(0.0).y);
    let to = at + vec2(10.0, 0.0);
    fixture.hover(at);
    fixture.frame_with(vec![
        primary_button(at, true),
        pointer_moved(to),
        primary_button(to, false),
    ]);
    fixture.harness.run();
    assert_close(fixture.app().track_list_width(), 210.0, "届いた動き");
    // 離しが届いていれば、この後の動きで幅は変わらない
    fixture.hover(to + vec2(50.0, 0.0));
    assert_close(fixture.app().track_list_width(), 210.0, "離した後");
}

/// 境界の上に重ねて開いたメニューは、今までどおり項目を押せる。
#[test]
fn a_menu_over_a_border_is_still_pressable() {
    for gesture in [Click, ClickInOneFrame, OneFrameDrag(vec2(2.0, 0.0))] {
        let mut fixture = border_scene("bp-menu");
        fixture.click_menu("トラック");
        let item = fixture.menu_item("トラックを削除");
        let item = item.map_or(egui::Rect::NOTHING, |node| node.rect());
        let x = fixture.list_line() - 3.0;
        assert!(
            item.left() <= x && x <= item.right(),
            "項目 {item:?} が境界 (x = {x}) に重なる"
        );
        assert!(item.top() > must(fixture.app().layout().upper, "upper").top());
        fixture.perform(pos2(x, item.center().y), gesture);
        assert_eq!(fixture.track_count(), 2, "{gesture:?}: 項目が押される");
        assert_close(fixture.app().track_list_width(), 200.0, "境界は動かない");
    }
}

// ---- B6: 離されずに残っている押し ----

/// 残っている押しを `from` で始めて `to` まで動かし、境界 `border` を押して、右へ 100 px 動かして離す。
/// 境界を押す直前の表示開始時刻を返す。
fn press_border_while_holding(
    fixture: &mut Fixture,
    from: Pos2,
    to: Pos2,
    border: Pos2,
) -> Seconds {
    fixture.hover(from);
    fixture.frame_with(vec![primary_button(from, true)]);
    fixture.frame_with(vec![pointer_moved(to)]);
    let view_start = fixture.app().viewport().start_sec;
    // 動きを挟まずに、境界の上の押しだけを届ける
    fixture.frame_with(vec![primary_button(border, true)]);
    fixture.harness.run();
    let later = border + vec2(100.0, 0.0);
    fixture.frame_with(vec![pointer_moved(later)]);
    fixture.frame_with(vec![primary_button(later, false)]);
    fixture.harness.run();
    view_start
}

/// 残っている押しの x (`x`) の下の、下段の境界の上と、トラック一覧の境界の上の位置。 ペインを既定の大きさに
/// 戻してから求める。
fn held_borders(fixture: &mut Fixture, x: f32) -> [(&'static str, Pos2); 4] {
    fixture.reset_panes();
    let y = fixture.lanes_pos(0.0, 200.0).y;
    [
        ("下段の線ちょうど", pos2(x, fixture.lower_line())),
        ("下段の途中", pos2(x, fixture.lower_line() + 3.0)),
        ("一覧の線ちょうど", pos2(fixture.list_line(), y)),
        ("一覧の途中", pos2(fixture.list_line() - 3.0, y)),
    ]
}

#[test]
fn b6_a_held_ruler_press_applies_nothing_after_a_border_press() {
    let mut fixture = border_scene("bp-b6r");
    let before = fixture.border_values();
    let from = fixture.ruler_pos(350.0);
    for moved in [2.0, 50.0] {
        for (name, border) in held_borders(&mut fixture, from.x + moved) {
            fixture.reset_panes();
            press_border_while_holding(&mut fixture, from, from + vec2(moved, 0.0), border);
            assert_eq!(fixture.border_values(), before, "{moved} px、{name}");
        }
    }
}

#[test]
fn b6_a_held_scrollbar_press_applies_nothing_after_a_border_press() {
    let mut fixture = border_scene("bp-b6s");
    let [groove, thumb, _] = fixture.lower_border_xs();
    let y = fixture.scrollbar_pos(0.0).y;
    for (part, x) in [groove, thumb] {
        for moved in [2.0, 50.0] {
            for (name, border) in held_borders(&mut fixture, x + moved) {
                fixture.reset_panes();
                let lane = fixture.lanes_pos(250.0, 10.0);
                fixture.hover(lane);
                fixture.lines(-20.0, SHIFT);
                fixture.lines(2.0, SHIFT);
                let before = fixture.border_values();
                assert_eq!(before.view_start, Seconds(2.0));
                let at_border_press = press_border_while_holding(
                    &mut fixture,
                    pos2(x, y),
                    pos2(x + moved, y),
                    border,
                );
                // つまみのドラッグですでに動いた表示の位置は、そのまま。 ほかは何も適用しない
                let after = fixture.border_values();
                let what = format!("{part}、{moved} px、{name}");
                assert_eq!(after.view_start, at_border_press, "{what}");
                if part == "つまみの下" && moved >= 4.0 {
                    assert!(after.view_start > Seconds(2.0), "{what}: {after:?}");
                    let bar = must(fixture.app().layout().scrollbar, "scrollbar");
                    // つまみの移動量 50 px 分だけ動く (境界を押した後の 100 px は適用しない)
                    let moved_sec = after.view_start.0 - 2.0;
                    let at_most = f64::from(moved) * 20.0 / f64::from(bar.width()) + 0.01;
                    assert!(moved_sec <= at_most, "{what}: {moved_sec} 秒");
                } else {
                    assert_eq!(after.view_start, Seconds(2.0), "{what}");
                }
                assert_eq!(
                    Untouched {
                        view_start: before.view_start,
                        ..after
                    },
                    before,
                    "{what}"
                );
            }
        }
    }
}

#[test]
fn b6_a_held_lane_press_is_committed_once_at_the_value_when_the_border_is_pressed() {
    let mut fixture = border_scene("bp-b6l");
    let from = fixture.lane_pos(350.0, 0);
    // 2 px はドラッグにならない。 50 px は 0.5 秒 (8000 Hz で 4000 サンプル)
    for (moved, offset, pushed) in [(2.0, 0, 0), (50.0, 4000, 1)] {
        for (name, border) in held_borders(&mut fixture, from.x + moved) {
            fixture.reset_panes();
            let before = fixture.border_values();
            press_border_while_holding(&mut fixture, from, from + vec2(moved, 0.0), border);
            let what = format!("{moved} px、{name}");
            let mut expected = before.clone();
            expected.offsets[0] += offset;
            expected.history += pushed;
            assert_eq!(fixture.border_values(), expected, "{what}");
            assert!(!fixture.session().in_transaction(), "{what}");
            fixture.harness.key_press_modifiers(CTRL, Key::Z);
            fixture.harness.run();
            if pushed == 0 {
                // 何も確定していないときの「元に戻す」は、場面を準備した履歴を戻すので、「やり直す」で元に戻す
                fixture.harness.key_press_modifiers(CTRL, Key::Y);
                fixture.harness.run();
            }
            assert_eq!(fixture.border_values().offsets, [0, 0, 0], "{what}: 戻した");
        }
    }
}

// ---- B7: 境界が重なる所と、動かないとき ----

#[test]
fn b7_only_one_border_starts_where_borders_overlap() {
    let mut fixture = border_scene("bp-b7a");
    let before = fixture.border_values();
    // (場所, 位置, 動かす量, 期待する (一覧の幅, 右ペインの幅, 下段の高さ))
    let (list, side, lower) = (
        fixture.list_line(),
        fixture.side_line(),
        fixture.lower_line(),
    );
    let cases = [
        (
            "一覧と下段の重なる点",
            pos2(list - 3.0, lower),
            vec2(10.0, -10.0),
            (200.0, 280.0, 433.0),
        ),
        (
            "タイムラインの左下の角",
            pos2(list, lower),
            vec2(10.0, -10.0),
            (200.0, 280.0, 433.0),
        ),
        (
            "タイムラインの右下の角",
            pos2(side, lower),
            vec2(-10.0, -10.0),
            (200.0, 290.0, 423.0),
        ),
        (
            "右ペインと下段の重なる線",
            pos2(side, lower + 3.0),
            vec2(-10.0, -10.0),
            (200.0, 290.0, 423.0),
        ),
    ];
    for (name, at, delta, moved) in cases {
        for gesture in gestures(&[delta]) {
            fixture.reset_panes();
            fixture.perform(at, gesture);
            let what = format!("{name}、{gesture:?}");
            assert_eq!(fixture.border_values(), before, "{what}");
            let (list_width, side_width, lower_height) = if gesture.delta() == Vec2::ZERO {
                (200.0, 280.0, 423.0)
            } else {
                moved
            };
            assert_close(fixture.app().track_list_width(), list_width, &what);
            assert_close(fixture.app().side_pane_width(), side_width, &what);
            assert_close(f64::from(fixture.app().lower_height()), lower_height, &what);
        }
    }
}

#[test]
fn b7_a_border_at_its_width_limit_starts_nothing_else() {
    let mut fixture = border_scene("bp-b7b");
    let before = fixture.border_values();
    // (境界, 上限か下限の幅, 限界より先へ動かす向き)
    let cases = [
        ("一覧", 120.0, -10.0),
        ("一覧", 480.0, 10.0),
        ("右ペイン", 200.0, 10.0),
        ("右ペイン", 480.0, -10.0),
    ];
    let [ruler, row, plus] = fixture.heights();
    for (border, width, further) in cases {
        for offset in OFFSETS {
            for (height, y) in [ruler, row, plus] {
                for gesture in gestures(&[vec2(further, 0.0)]) {
                    let state = fixture.harness.state_mut();
                    state.restore_panes(PaneSizes {
                        upper_height: None,
                        track_list_width: Some(if border == "一覧" { width } else { 200.0 }),
                        side_pane_width: Some(if border == "一覧" { 280.0 } else { width }),
                    });
                    fixture.harness.run();
                    let at = if border == "一覧" {
                        pos2(fixture.list_line() - offset, y)
                    } else {
                        pos2(fixture.side_line() + offset, y)
                    };
                    fixture.perform(at, gesture);
                    let what =
                        format!("{border} {width} px、線から {offset} px、{height}、{gesture:?}");
                    assert_eq!(fixture.border_values(), before, "{what}");
                    let actual = if border == "一覧" {
                        fixture.app().track_list_width()
                    } else {
                        fixture.app().side_pane_width()
                    };
                    assert_close(actual, f64::from(width), &what);
                }
            }
        }
    }
}

#[test]
fn b7_a_lower_border_that_cannot_move_starts_nothing_else() {
    // 列の高さは 879 px。 ウィンドウを 640 px 縮めると 239 px、639 px 縮めると 240 px
    for (shrink, column) in [(640.0, 239.0), (639.0, 240.0)] {
        let mut fixture = border_scene("bp-b7c");
        fixture.change_window_height(-shrink);
        let upper = must(fixture.app().layout().upper, "upper").height();
        let lower = must(fixture.app().layout().lower, "lower").height();
        assert_close(f64::from(upper + lower), column, "列の高さ");
        let before = fixture.border_values();
        let [groove, thumb, plus] = fixture.lower_border_xs();
        for (name, x) in [groove, thumb, plus] {
            for offset in OFFSETS {
                for gesture in gestures(&[vec2(0.0, 10.0), vec2(0.0, -10.0), vec2(10.0, 0.0)]) {
                    let at = pos2(x, fixture.lower_line() + offset);
                    fixture.perform(at, gesture);
                    let what = format!("列 {column} px、{name}、線から {offset} px、{gesture:?}");
                    assert_eq!(fixture.border_values(), before, "{what}");
                    assert_close(
                        f64::from(must(fixture.app().layout().lower, "lower").height()),
                        f64::from(lower),
                        &what,
                    );
                }
            }
        }
    }
}

// ---- B8: カーソル、描画、ループ範囲の端、Tab キー ----

#[test]
fn b8_the_grab_ranges_and_cursors_are_unchanged() {
    let mut fixture = border_scene("bp-b8a");
    let y = fixture.lanes_pos(0.0, 120.0).y;
    let x = fixture.lanes_pos(500.0, 0.0).x;
    let (list, side, lower) = (
        fixture.list_line(),
        fixture.side_line(),
        fixture.lower_line(),
    );
    let cases = [
        (pos2(list, y), CursorIcon::ResizeHorizontal),
        (pos2(list - 6.0, y), CursorIcon::ResizeHorizontal),
        (pos2(list - 6.5, y), CursorIcon::Default),
        (pos2(side, y), CursorIcon::ResizeHorizontal),
        (pos2(side + 6.0, y), CursorIcon::ResizeHorizontal),
        (pos2(side + 6.5, y), CursorIcon::Default),
        (pos2(x, lower), CursorIcon::ResizeVertical),
        (pos2(x, lower + 6.0), CursorIcon::ResizeVertical),
        (pos2(x, lower + 6.5), CursorIcon::Default),
    ];
    for (pos, cursor) in cases {
        fixture.hover(pos);
        assert_eq!(fixture.cursor_icon(), cursor, "{pos:?}");
    }
}

#[test]
fn b8_the_cursor_stays_while_a_border_is_dragged() {
    let mut fixture = border_scene("bp-b8f");
    let y = fixture.lanes_pos(0.0, 120.0).y;
    let x = fixture.lanes_pos(500.0, 0.0).x;
    let (list, side, lower) = (
        fixture.list_line(),
        fixture.side_line(),
        fixture.lower_line(),
    );
    let top = must(fixture.app().layout().upper, "upper").top();
    // (押す位置, 少し動いた位置, 限界より先で境界から離れた位置, カーソル)
    let cases = [
        (
            pos2(list - 3.0, y),
            pos2(list + 7.0, y),
            pos2(list + 400.0, y),
            CursorIcon::ResizeHorizontal,
        ),
        (
            pos2(side + 3.0, y),
            pos2(side - 7.0, y),
            pos2(side - 400.0, y),
            CursorIcon::ResizeHorizontal,
        ),
        (
            pos2(x, lower + 3.0),
            pos2(x, lower - 7.0),
            pos2(x, top + 10.0),
            CursorIcon::ResizeVertical,
        ),
    ];
    for (at, near, far, cursor) in cases {
        fixture.reset_panes();
        fixture.hover(at);
        fixture.frame_with(vec![primary_button(at, true)]);
        for to in [near, far] {
            fixture.frame_with(vec![pointer_moved(to)]);
            fixture.harness.run();
            assert_eq!(fixture.cursor_icon(), cursor, "{at:?} から {to:?}");
        }
        fixture.frame_with(vec![primary_button(far, false)]);
        fixture.harness.run();
    }
}

#[test]
fn b8_the_range_edges_are_not_grabbed_on_the_side_pane_border() {
    // 端を、表示の右端 (境界の線。 12 秒) に置く
    for (label, is_loop) in [("bp-b8g", true), ("bp-b8h", false)] {
        let mut fixture = border_scene(label);
        if is_loop {
            assert!(
                fixture
                    .session_mut()
                    .set_loop_range(Some((Seconds(10.0), Seconds(12.0))))
            );
        } else {
            fixture
                .harness
                .state_mut()
                .put_selection_for_test(Seconds(8.0), Seconds(12.0));
        }
        fixture.harness.run();
        let before = fixture.border_values();
        let y = fixture.ruler_pos(0.0).y;
        for gesture in gestures(&[vec2(-100.0, 0.0)]) {
            fixture.reset_panes();
            let at = pos2(fixture.side_line(), y);
            fixture.hover(at);
            assert_eq!(fixture.cursor_icon(), CursorIcon::ResizeHorizontal);
            fixture.perform(at, gesture);
            assert_eq!(fixture.border_values(), before, "{label}、{gesture:?}");
        }
        // 境界のすぐ外側 (線の 1 px タイムライン側) では、今までどおりつかめる
        fixture.reset_panes();
        let at = pos2(fixture.side_line() - 1.0, y);
        fixture.drag(at, at + vec2(-100.0, 0.0));
        if is_loop {
            assert_eq!(
                fixture.session().loop_range(),
                Some((Seconds(10.0), Seconds(11.0)))
            );
        } else {
            assert_eq!(
                fixture.app().selection(),
                Some((Seconds(8.0), Seconds(11.0)))
            );
        }
    }
}

#[test]
fn b8_hovering_and_pressing_a_border_paints_nothing_new() {
    let mut fixture = border_scene("bp-b8b");
    // インスペクターの中身がスクロールすると、ポインターを中に置いただけでスクロールバーが出る。 中身が入る高さにする
    // (#417 で部品と下の 2 つの欄が高くなった)
    fixture.raise_window(160.0);
    for mode in ["ガイド", "詳細"] {
        fixture.click_button(mode);
        let away = fixture.lanes_pos(500.0, 300.0);
        fixture.hover(away);
        let baseline = fixture.shapes();
        let y = fixture.lanes_pos(0.0, 120.0).y;
        let x = fixture.lanes_pos(500.0, 0.0).x;
        let (list, side, lower) = (
            fixture.list_line(),
            fixture.side_line(),
            fixture.lower_line(),
        );
        for offset in OFFSETS {
            for pos in [
                pos2(list - offset, y),
                pos2(side + offset, y),
                pos2(x, lower + offset),
            ] {
                fixture.hover(pos);
                assert!(fixture.shapes() == baseline, "{mode}: {pos:?} に乗せた");
                // 動かさずに押している間
                fixture.frame_with(vec![primary_button(pos, true)]);
                fixture.harness.run();
                assert!(fixture.shapes() == baseline, "{mode}: {pos:?} を押している");
                fixture.frame_with(vec![primary_button(pos, false)]);
                fixture.harness.run();
            }
        }
    }
}

#[test]
fn b8_the_loop_edge_is_not_grabbed_on_the_track_list_border() {
    let mut fixture = border_scene("bp-b8c");
    // ループ範囲の始めの線を、表示の左端 (境界の線) に置く
    assert!(
        fixture
            .session_mut()
            .set_loop_range(Some((Seconds(2.0), Seconds(4.0))))
    );
    fixture.harness.run();
    let before = fixture.border_values();
    let y = fixture.ruler_pos(0.0).y;
    for offset in OFFSETS {
        for gesture in gestures(&[vec2(100.0, 0.0)]) {
            fixture.reset_panes();
            let at = pos2(fixture.list_line() - offset, y);
            fixture.hover(at);
            assert_eq!(fixture.cursor_icon(), CursorIcon::ResizeHorizontal);
            fixture.perform(at, gesture);
            assert_eq!(
                fixture.border_values(),
                before,
                "線から {offset} px、{gesture:?}"
            );
        }
    }
    // 境界のすぐ外側 (線の 1 px タイムライン側) では、今までどおりつかめる
    fixture.reset_panes();
    let at = pos2(fixture.list_line() + 1.0, y);
    fixture.drag(at, at + vec2(100.0, 0.0));
    assert_eq!(
        fixture.session().loop_range(),
        Some((Seconds(3.0), Seconds(4.0)))
    );
}

#[test]
fn b8_the_selection_edge_is_not_grabbed_on_the_track_list_border() {
    let mut fixture = border_scene("bp-b8e");
    // 範囲選択の始めの端を、表示の左端 (境界の線) に置く
    fixture
        .harness
        .state_mut()
        .put_selection_for_test(Seconds(2.0), Seconds(4.0));
    fixture.harness.run();
    let before = fixture.border_values();
    assert_eq!(before.selection, Some((Seconds(2.0), Seconds(4.0))));
    let y = fixture.ruler_pos(0.0).y;
    for offset in OFFSETS {
        for gesture in gestures(&[vec2(100.0, 0.0)]) {
            fixture.reset_panes();
            let at = pos2(fixture.list_line() - offset, y);
            fixture.hover(at);
            assert_eq!(fixture.cursor_icon(), CursorIcon::ResizeHorizontal);
            fixture.perform(at, gesture);
            assert_eq!(
                fixture.border_values(),
                before,
                "線から {offset} px、{gesture:?}"
            );
        }
    }
    // 境界のすぐ外側 (線の 1 px タイムライン側) では、今までどおりつかめる
    fixture.reset_panes();
    let at = pos2(fixture.list_line() + 1.0, y);
    fixture.drag(at, at + vec2(100.0, 0.0));
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(3.0), Seconds(4.0)))
    );
}

#[test]
fn b8_the_tab_key_does_not_stop_on_a_border() {
    let mut fixture = border_scene("bp-b8d");
    for mode in ["ガイド", "詳細"] {
        fixture.click_button(mode);
        let layout = fixture.app().layout();
        let handles = [
            must(layout.resize_handle, "resize_handle"),
            must(layout.side_pane_handle, "side_pane_handle"),
            must(layout.lower_handle, "lower_handle"),
        ];
        let mut visited = std::collections::HashSet::new();
        for _ in 0..150 {
            fixture.harness.key_press(Key::Tab);
            fixture.harness.run();
            let focused = fixture.harness.ctx.memory(|memory| memory.focused());
            let Some(id) = focused else {
                continue;
            };
            visited.insert(id);
            let rect = fixture.harness.ctx.read_response(id).map(|r| r.rect);
            if let Some(rect) = rect {
                assert!(
                    !handles.iter().any(|handle| handle.contains_rect(rect)),
                    "{mode}: Tab キーが境界 {rect:?} に止まる"
                );
            }
        }
        assert!(
            visited.len() > 5,
            "{mode}: Tab キーで部品を回る ({})",
            visited.len()
        );
    }
}

// ---- B9: 境界のすぐ外側 ----

#[test]
fn b9_the_timeline_side_of_a_border_works_as_before() {
    let mut fixture = border_scene("bp-b9a");
    let ruler = fixture.ruler_pos(0.0).y;
    let row = fixture.lanes_pos(0.0, 120.0).y;
    let plus = fixture.zoom_rect().center().y;

    // 一覧の境界の線の 1 px タイムライン側: 表示の左端 (2 秒) の 0.01 秒後
    let x = fixture.list_line() + 1.0;
    fixture.perform(pos2(x, ruler), Click);
    assert_eq!(fixture.app().playhead(), Seconds(2.01));
    fixture.perform(pos2(fixture.ruler_pos(300.0).x, ruler), Click);
    fixture.perform(pos2(x, row), Click);
    assert_eq!(fixture.app().playhead(), Seconds(2.01));
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));
    fixture.perform(pos2(x, row), OneFrameDrag(vec2(50.0, 0.0)));
    assert_eq!(fixture.track_at(1).offset.0, 4000);

    // 右ペインの境界の線の 1 px タイムライン側: 表示の右端 (12 秒) の 0.01 秒前
    let x = fixture.side_line() - 1.0;
    fixture.perform(pos2(x, ruler), Click);
    assert_eq!(fixture.app().playhead(), Seconds(11.99));
    fixture.perform(pos2(fixture.ruler_pos(300.0).x, ruler), Click);
    fixture.perform(pos2(x, row), Click);
    assert_eq!(fixture.app().playhead(), Seconds(11.99));
    let zoom = fixture.app().viewport().pixels_per_second;
    fixture.perform(pos2(x, plus), Click);
    assert!(fixture.app().viewport().pixels_per_second > zoom);
}

#[test]
fn b9_the_scrollbar_side_of_the_lower_border_works_as_before() {
    let mut fixture = border_scene("bp-b9b");
    let [groove, thumb, _] = fixture.lower_border_xs();
    let y = fixture.lower_line() - 1.0;
    fixture.perform(pos2(thumb.1, y), OneFrameDrag(vec2(20.0, 0.0)));
    assert!(fixture.app().viewport().start_sec > Seconds(2.0), "つまみ");
    let start = fixture.app().viewport().start_sec;
    fixture.perform(pos2(groove.1, y), Click);
    assert!(fixture.app().viewport().start_sec > start, "溝");
}

#[test]
fn b9_the_panel_side_beyond_6_px_works_as_before() {
    let mut fixture = border_scene("bp-b9c");
    // 内側の端 (6 px) のすぐ外
    let row = pos2(fixture.list_line() - 7.0, fixture.lanes_pos(0.0, 120.0).y);
    fixture.perform(row, Click);
    assert_eq!(fixture.app().selected_track(), Some(fixture.track_id(1)));

    let x = fixture.button_rect("ミキサー").center().x;
    let tab = pos2(x, fixture.lower_line() + 7.0);
    fixture.perform(tab, Click);
    assert_eq!(fixture.app().lower_tab(), LowerTab::MixerTab);

    let y = must(fixture.app().layout().side_pane_tabs, "side_pane_tabs")
        .center()
        .y;
    let detail = fixture.button_rect("詳細").center().x;
    fixture.perform(pos2(detail, y), Click);
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Detail);
    fixture.perform(pos2(fixture.side_line() + 7.0, y), Click);
    assert_eq!(fixture.app().side_pane_mode(), SidePaneMode::Guide);
}

/// ポインターが境界の上にあっても、ポインターを使わない押下でボタンが働く。
#[test]
fn b9_a_press_without_the_pointer_works_while_the_pointer_is_on_a_border() {
    let mut fixture = border_scene("bp-b9d");
    let at = pos2(fixture.side_line(), fixture.zoom_rect().center().y);
    fixture.hover(at);
    let zoom = fixture.app().viewport().pixels_per_second;
    fixture
        .harness
        .get_by_role_and_label(Role::Button, "拡大")
        .click_accesskit();
    fixture.harness.run();
    assert!(fixture.app().viewport().pixels_per_second > zoom);
}

// ---- B10: 右ペインとトラック一覧を隠したとき ----

#[test]
fn b10_hidden_panels_leave_no_border() {
    let mut fixture = border_scene("bp-b10");
    let shown_list = fixture.list_line();
    let shown_side = fixture.side_line();
    fixture.toggle_panel("右ペイン");
    fixture.toggle_panel("トラック一覧");
    let timeline = must(fixture.app().layout().timeline, "timeline");
    let row = fixture.lanes_pos(0.0, 120.0).y;
    // 画面の左右の端と、出しているときに境界になる範囲
    let xs = [
        timeline.left(),
        timeline.left() + 3.0,
        timeline.left() + 6.0,
        shown_list - 3.0,
        shown_side + 3.0,
        timeline.right() - 6.0,
        timeline.right() - 3.0,
        timeline.right(),
    ];
    for x in xs {
        fixture.perform(fixture.ruler_pos(300.0), Click);
        let before = fixture.app().playhead();
        fixture.perform(pos2(x, row), Click);
        assert_ne!(fixture.app().playhead(), before, "x = {x}");
    }
    for x in [timeline.right() - 6.0, timeline.right() - 1.0] {
        let zoom = fixture.app().viewport().pixels_per_second;
        fixture.perform(pos2(x, fixture.zoom_rect().center().y), Click);
        assert!(fixture.app().viewport().pixels_per_second > zoom, "x = {x}");
    }
}
