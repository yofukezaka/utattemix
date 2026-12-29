//! すべてのスライダーの枠 (キーボードのフォーカス) と、枠がある間の ← / → (feature doc f212 の検証項目 K1〜K7。
//! design doc の `### スライダーのフォーカスとキー`)。
//!
//! 対象は、「詳細」の音量・パン・揺れ・ふらつき・補正率・タイミングの強さと、トラック一覧の音量と、ガイドの ①-4 の
//! 揺れの 8 本。 場面は `app_tests/timing_drag.rs` の `lone` (音符 1 つ) を使い、← / → が音符を動かしたかを
//! 手動の時刻 (10 ms) で見る。 枠は、描いた図形の白い 1 px の角 12 px の四角で見つける。

use std::collections::BTreeSet;

use egui::accesskit::Role;
use egui::{CornerRadius, Key, PointerButton, Rect, Stroke, StrokeKind, pos2};
use vox_core::{Cents, Command, NoteId, SessionEvent, ViewSettings};

use super::note_selection::{at, ids};
use super::playback_paging::button_event;
use super::timing_drag::{BODY_Y, lone, note_of, span, timing_of};
use super::*;
use crate::test_shapes::{near, painted_shapes};
use crate::toolbar::ToolbarCommand;

/// 対象のスライダー。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Which {
    Volume,
    Pan,
    Modulation,
    Drift,
    Rate,
    Timing,
    ListVolume,
    GuideModulation,
}

pub(super) const ALL: [Which; 8] = [
    Which::Volume,
    Which::Pan,
    Which::Modulation,
    Which::Drift,
    Which::Rate,
    Which::Timing,
    Which::ListVolume,
    Which::GuideModulation,
];

impl Which {
    /// 読み上げの名前。
    pub(super) fn label(self) -> &'static str {
        match self {
            Which::Volume => "音量スライダー",
            Which::Pan => "パンスライダー",
            Which::Modulation | Which::GuideModulation => "揺れ",
            Which::Drift => "ふらつき",
            Which::Rate => "補正率",
            Which::Timing => "タイミングの強さ",
            Which::ListVolume => "「cover」の音量",
        }
    }

    /// 値が動く範囲。
    pub(super) fn range(self) -> (f64, f64) {
        match self {
            Which::Volume | Which::ListVolume => (-60.0, 6.0),
            Which::Pan => (-1.0, 1.0),
            Which::Modulation | Which::Drift | Which::GuideModulation => (0.0, 200.0),
            Which::Rate | Which::Timing => (0.0, 100.0),
        }
    }

    pub(super) fn is_percent(self) -> bool {
        matches!(self, Which::Rate | Which::Timing)
    }
}

/// 描いた枠。
#[derive(Debug)]
struct Frame {
    rect: Rect,
    clip: Rect,
    corner: CornerRadius,
    stroke: Stroke,
    kind: StrokeKind,
    fill: Color32,
}

impl Fixture {
    /// 直近の描画の、見えているスライダーの枠 (白の 1 px、角 12 px の四角)。
    fn slider_frames(&self) -> Vec<Frame> {
        fn collect(shape: &Shape, clip: Rect, out: &mut Vec<Frame>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, clip, out)),
                Shape::Rect(shape)
                    if shape.stroke == Stroke::new(1.0, Color32::WHITE)
                        && shape.corner_radius == CornerRadius::same(12)
                        && shape.rect.intersect(clip).is_positive() =>
                {
                    out.push(Frame {
                        rect: shape.rect,
                        clip,
                        corner: shape.corner_radius,
                        stroke: shape.stroke,
                        kind: shape.stroke_kind,
                        fill: shape.fill,
                    });
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &self.harness.output().shapes {
            collect(&clipped.shape, clipped.clip_rect, &mut out);
        }
        out
    }

    /// スライダー `which` の部品の矩形 (読み上げのノードの矩形)。
    #[track_caller]
    pub(super) fn slider_rect(&self, which: Which) -> Rect {
        let nodes: Vec<_> = self
            .harness
            .query_all_by_role_and_label(Role::Slider, which.label())
            .map(|node| node.rect())
            .collect();
        assert_eq!(nodes.len(), 1, "{which:?} のスライダーは 1 つ");
        nodes[0]
    }

    /// スライダー `which` の読み上げの値。
    #[track_caller]
    pub(super) fn slider_value(&self, which: Which) -> f64 {
        let value = self
            .harness
            .get_by_role_and_label(Role::Slider, which.label())
            .accesskit_node()
            .numeric_value();
        assert!(value.is_some(), "{which:?} の値");
        value.unwrap_or(f64::NAN)
    }

    /// つまみの中心の位置。
    pub(super) fn knob_pos(&self, which: Which) -> Pos2 {
        let rect = self.slider_rect(which);
        let (min, max) = which.range();
        let ratio = ((self.slider_value(which) - min) / (max - min)) as f32;
        pos2(
            rect.left() + 8.0 + (rect.width() - 16.0) * ratio,
            rect.center().y,
        )
    }

    /// 枠が `which` のスライダーの部品の上にちょうど 1 つ描かれている。
    #[track_caller]
    pub(super) fn assert_frame_on(&self, which: Which, what: &str) {
        let frames = self.slider_frames();
        assert_eq!(frames.len(), 1, "{which:?} {what}: 枠の数 {frames:?}");
        let rect = self.slider_rect(which);
        assert!(
            near(frames[0].rect, rect),
            "{which:?} {what}: 枠 {:?} は部品 {rect:?} の上のはず",
            frames[0].rect
        );
    }

    #[track_caller]
    pub(super) fn assert_no_frame(&self, what: &str) {
        let frames = self.slider_frames();
        assert!(frames.is_empty(), "{what}: 枠がない {frames:?}");
    }

    /// 1 回の描画で、左ボタンを `pos` で押す。
    pub(super) fn press_frame(&mut self, pos: Pos2) {
        self.frame_with(vec![
            Event::PointerMoved(pos),
            button_event(pos, PointerButton::Primary, true),
        ]);
    }

    /// 1 回の描画で、左ボタンを `pos` で離す。
    pub(super) fn release_frame(&mut self, pos: Pos2) {
        self.frame_with(vec![
            Event::PointerMoved(pos),
            button_event(pos, PointerButton::Primary, false),
        ]);
    }

    /// `pos` で左ボタンを押して離し、落ち着くまで描く。
    fn click_in_frames(&mut self, pos: Pos2) {
        self.press_frame(pos);
        self.release_frame(pos);
        self.harness.run();
    }

    /// スライダー `which` のつまみをクリックする (値は変えない)。
    pub(super) fn click_knob(&mut self, which: Which) {
        let pos = self.knob_pos(which);
        self.click_in_frames(pos);
    }

    /// 1 回の描画に `keys` の押下を入れ、落ち着くまで描く。
    pub(super) fn send_keys(&mut self, keys: &[(Modifiers, Key)]) {
        self.frame_with(
            keys.iter()
                .map(|&(mods, key)| key_event(mods, key))
                .collect(),
        );
        // 再生が始まると描き直しが続くので、`run` でなく決まった回数だけ描く
        self.harness.run_steps(3);
    }

    pub(super) fn send_key(&mut self, mods: Modifiers, key: Key) {
        self.send_keys(&[(mods, key)]);
    }

    /// プロジェクトを開いた出来事を渡して、差し替えの後の画面の状態にする。
    fn replace_project(&mut self) {
        let ctx = self.harness.ctx.clone();
        self.harness.state_mut().handle_event_for_test(
            &ctx,
            SessionEvent::ProjectOpened {
                path: PathBuf::from("replaced.voxproj"),
                view: ViewSettings::default(),
            },
        );
    }

    /// フォーカスのある部品。
    fn focused(&self) -> Option<egui::Id> {
        self.harness.ctx.memory(|memory| memory.focused())
    }

    /// ステータス表示の中央 (押しても何も起こらない場所)。
    pub(super) fn blank_pos(&self) -> Pos2 {
        let status = must(self.app().layout().status, "status");
        pos2(status.right() - 20.0, status.center().y)
    }
}

pub(super) fn key_event(modifiers: Modifiers, key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

pub(super) const NONE: Modifiers = Modifiers::NONE;
pub(super) const RIGHT: Key = Key::ArrowRight;
pub(super) const LEFT: Key = Key::ArrowLeft;

/// 音符 1 つの場面で、`which` のスライダーが出る画面にする。 音符は選んでいない。
pub(super) fn scene_without_notes(label: &str, which: Which) -> Fixture {
    let mut fixture = lone(label);
    fixture.click_row(0);
    if which == Which::GuideModulation {
        fixture.show_guide();
        fixture.raise_window(200.0);
    } else {
        fixture.show_detail_with_room();
    }
    fixture.assert_no_frame("場面の始め");
    fixture
}

/// `scene_without_notes` の音符 1 を選んだ場面。
pub(super) fn scene(label: &str, which: Which) -> Fixture {
    let mut fixture = scene_without_notes(label, which);
    fixture.select_notes_of(0, &[1]);
    fixture
}

// ---- K1: 付くとき ----

#[test]
fn k1_pressing_any_slider_frames_it_in_the_press_frame() {
    for which in ALL {
        for gesture in ["つまみのクリック", "溝のクリック", "ドラッグ"] {
            let mut fixture = scene("f212-k1-press", which);
            let rect = fixture.slider_rect(which);
            let knob = fixture.knob_pos(which);
            let rail = pos2(rect.left() + rect.width() * 0.25, rect.center().y);
            let pos = if gesture == "つまみのクリック" {
                knob
            } else {
                rail
            };
            fixture.press_frame(pos);
            fixture.assert_frame_on(which, &format!("{gesture}: 押した描画"));
            if gesture == "ドラッグ" {
                let to = pos + vec2(rect.width() * 0.3, 0.0);
                fixture.frame_with(vec![Event::PointerMoved(to)]);
                fixture.assert_frame_on(which, "ドラッグ中");
                fixture.release_frame(to);
            } else {
                fixture.release_frame(pos);
            }
            fixture.assert_frame_on(which, &format!("{gesture}: 離した描画"));
            fixture.harness.run();
            fixture.assert_frame_on(which, &format!("{gesture}: その後"));
        }
    }
}

#[test]
fn k1_tab_gives_the_same_frame_to_every_slider() {
    let detail = [
        Which::Volume,
        Which::Pan,
        Which::Modulation,
        Which::Drift,
        Which::Rate,
        Which::Timing,
        Which::ListVolume,
    ];
    for (first, expected) in [
        (Which::Volume, &detail[..]),
        (Which::GuideModulation, &[Which::GuideModulation][..]),
    ] {
        let mut fixture = scene("f212-k1-tab", first);
        let mut framed: Vec<Which> = Vec::new();
        for _ in 0..80 {
            fixture.harness.key_press(Key::Tab);
            fixture.harness.run();
            let frames = fixture.slider_frames();
            assert!(frames.len() <= 1, "枠は 1 つまで: {frames:?}");
            if let Some(frame) = frames.first() {
                // トラック一覧のスライダーは、行の数だけある
                let in_list = fixture
                    .app()
                    .layout()
                    .track_volume_sliders
                    .iter()
                    .any(|shown| near(shown.slider.rect, frame.rect));
                let found = expected
                    .iter()
                    .copied()
                    .find(|which| near(fixture.slider_rect(*which), frame.rect));
                assert!(found.is_some() || in_list, "枠はスライダーの上: {frame:?}");
                framed.extend(found);
            }
        }
        for which in expected {
            assert!(framed.contains(which), "Tab で {which:?} に枠が付く");
        }
    }
}

#[test]
fn k1_a_disabled_scale_slider_gets_no_frame() {
    for which in [Which::Modulation, Which::Drift, Which::GuideModulation] {
        let mut fixture = scene_without_notes("f212-k1-disabled", which);
        let rect = fixture.slider_rect(which);
        // 無効の部品は色が薄くなるので、色を問わず、部品の矩形に線のある四角がないことを見る
        let outlined = |fixture: &Fixture| {
            painted_shapes(&fixture.harness).iter().any(|shape| {
                matches!(shape, Shape::Rect(shape) if near(shape.rect, rect) && !shape.stroke.is_empty())
            })
        };
        fixture.press_frame(rect.center());
        assert!(
            !outlined(&fixture),
            "無効のスライダーを押した描画: {which:?}"
        );
        fixture.release_frame(rect.center());
        fixture.harness.run();
        assert!(!outlined(&fixture), "離した後: {which:?}");
    }
}

// ---- K2: 形 ----

#[test]
fn k2_the_frame_is_the_same_1px_white_shape_inside_the_part() {
    for which in ALL {
        let mut fixture = scene("f212-k2-shape", which);
        fixture.click_knob(which);
        fixture.assert_frame_on(which, "クリック");
        let frames = fixture.slider_frames();
        let frame = &frames[0];
        assert_eq!(frame.stroke, Stroke::new(1.0, Color32::WHITE), "{which:?}");
        assert_eq!(frame.corner, CornerRadius::same(12), "{which:?}");
        assert_eq!(frame.kind, StrokeKind::Inside, "{which:?}");
        assert_eq!(frame.fill, Color32::TRANSPARENT, "{which:?}");
    }
}

#[test]
fn k2_the_frame_of_a_half_hidden_list_row_is_clipped_to_the_list() {
    let mut fixture = lone("f212-k2-clip");
    fixture.click_row(0);
    let rect = fixture.slider_rect(Which::ListVolume);
    let upper = must(fixture.app().layout().upper, "upper");
    // 一覧の下端 (上段の下端) を、スライダーの中央にする
    fixture
        .harness
        .state_mut()
        .set_preferred_upper_height(rect.center().y - upper.top());
    fixture.harness.run();
    let list = must(fixture.app().layout().track_list, "track_list");
    let rect = fixture.slider_rect(Which::ListVolume);
    assert!(
        rect.top() < list.bottom() && list.bottom() < rect.bottom(),
        "前提: 部品 {rect:?} が一覧の下端 {} に隠れる",
        list.bottom()
    );
    fixture.click_in_frames(pos2(rect.center().x, rect.top() + 3.0));
    let frames = fixture.slider_frames();
    assert_eq!(frames.len(), 1, "枠 {frames:?}");
    assert!(
        frames[0].clip.bottom() <= list.bottom() + 0.1,
        "切り抜き {:?} は一覧 {list:?} の中",
        frames[0].clip
    );
    assert!(
        frames[0].rect.bottom() > list.bottom(),
        "枠の下は一覧の外なので、切り抜きが効く"
    );
}

// ---- K3: 枠がある間の ← / → ----

#[test]
fn k3_arrows_never_move_the_selected_note_while_a_slider_is_framed() {
    for which in ALL {
        let mut fixture = scene("f212-k3", which);
        fixture.click_knob(which);
        fixture.assert_frame_on(which, "押した後");
        for (mods, key) in [
            (NONE, LEFT),
            (NONE, RIGHT),
            (Modifiers::SHIFT, LEFT),
            (Modifiers::SHIFT, RIGHT),
            (Modifiers::CTRL, RIGHT),
            (Modifiers::ALT, RIGHT),
        ] {
            let value = fixture.slider_value(which);
            let history = fixture.history();
            fixture.send_key(mods, key);
            let what = format!("{which:?} {mods:?} {key:?}");
            assert_eq!(timing_of(&fixture, 1), None, "{what}: 音符は動かない");
            fixture.assert_frame_on(which, &what);
            if mods != NONE {
                assert_eq!(fixture.slider_value(which), value, "{what}: 値");
                assert_eq!(fixture.history(), history, "{what}: 履歴");
            } else if which.is_percent() {
                assert_eq!(fixture.history(), history, "{what}: 履歴");
            }
        }
    }
}

#[test]
fn k3_plain_arrows_move_the_percent_sliders_by_one_and_stop_at_the_ends() {
    for which in [Which::Rate, Which::Timing] {
        let mut fixture = scene("f212-k3-percent", which);
        fixture.click_knob(which);
        for (start, key, expected) in [
            (50.0, RIGHT, 51.0),
            (50.0, LEFT, 49.0),
            (0.0, LEFT, 0.0),
            (0.0, RIGHT, 1.0),
            (100.0, RIGHT, 100.0),
            (100.0, LEFT, 99.0),
        ] {
            fixture
                .harness
                .get_by_role_and_label(Role::Slider, which.label())
                .set_value_accesskit(start);
            fixture.harness.run();
            fixture.send_key(NONE, key);
            assert_eq!(
                fixture.slider_value(which),
                expected,
                "{which:?} {start} で {key:?}"
            );
        }
        fixture
            .harness
            .get_by_role_and_label(Role::Slider, which.label())
            .set_value_accesskit(50.0);
        fixture.harness.run();
        fixture.send_keys(&[(NONE, RIGHT), (NONE, RIGHT), (NONE, RIGHT)]);
        assert_eq!(fixture.slider_value(which), 53.0, "{which:?}: たまった押下");
        assert_eq!(timing_of(&fixture, 1), None, "{which:?}: 音符");
    }
}

// ---- K4: 外を押すと外れる ----

/// 枠を外す操作。 押した描画の直後に呼ぶ確かめのために、押すまでと、後始末を分けて持つ。
#[derive(Debug, Clone, Copy)]
enum Outside {
    /// 音符の本体のクリック。
    Note,
    /// ステータス表示で左ボタンを押して、`x` px 動かして離す。
    Move(f32),
    /// ステータス表示で左ボタンを押して、`frames` 回 (1 回 0.25 秒) 描いてから離す。
    Hold(u32),
    Button(PointerButton),
}

#[test]
fn k4_a_press_outside_removes_the_frame_at_once_and_arrows_move_the_note_again() {
    for which in ALL {
        for outside in [
            Outside::Note,
            Outside::Move(5.0),
            Outside::Move(7.0),
            Outside::Hold(3),
            Outside::Hold(4),
            Outside::Button(PointerButton::Secondary),
            Outside::Button(PointerButton::Middle),
        ] {
            let mut fixture = scene("f212-k4", which);
            fixture.click_knob(which);
            fixture.assert_frame_on(which, "押した後");
            let what = format!("{which:?} {outside:?}");
            let value = fixture.slider_value(which);
            let blank = fixture.blank_pos();
            match outside {
                Outside::Note => {
                    let pos = at(&fixture, 115.0, BODY_Y);
                    fixture.press_frame(pos);
                    fixture.assert_no_frame(&what);
                    fixture.release_frame(pos);
                }
                Outside::Move(distance) => {
                    fixture.press_frame(blank);
                    fixture.assert_no_frame(&what);
                    let to = blank - vec2(distance, 0.0);
                    fixture.frame_with(vec![Event::PointerMoved(to)]);
                    fixture.release_frame(to);
                }
                Outside::Hold(frames) => {
                    fixture.press_frame(blank);
                    fixture.assert_no_frame(&what);
                    for _ in 0..frames {
                        fixture.harness.step();
                    }
                    fixture.release_frame(blank);
                }
                Outside::Button(button) => {
                    fixture.frame_with(vec![
                        Event::PointerMoved(blank),
                        button_event(blank, button, true),
                    ]);
                    fixture.assert_no_frame(&what);
                    fixture.frame_with(vec![button_event(blank, button, false)]);
                }
            }
            fixture.harness.run();
            fixture.assert_no_frame(&what);
            fixture.send_key(NONE, RIGHT);
            assert_eq!(timing_of(&fixture, 1), span(1010, 300), "{what}: 音符");
            assert_eq!(fixture.slider_value(which), value, "{what}: 値");
        }
    }
}

#[test]
fn k4_a_press_on_a_menu_or_another_window_removes_the_frame() {
    for which in [Which::Volume, Which::Rate, Which::ListVolume] {
        for target in ["メニュー", "別ウィンドウ"] {
            let mut fixture = scene("f212-k4-layer", which);
            if target == "メニュー" {
                fixture.click_menu("編集");
            } else {
                fixture
                    .harness
                    .state_mut()
                    .run_toolbar_command(ToolbarCommand::ToggleTempoWindow);
                fixture.harness.run();
            }
            // 開いた状態で、Tab で移ったのと同じに、スライダーにフォーカスを置く
            fixture
                .harness
                .get_by_role_and_label(Role::Slider, which.label())
                .focus();
            fixture.harness.run();
            fixture.assert_frame_on(which, &format!("{target}: 前提"));
            let pos = if target == "メニュー" {
                fixture
                    .harness
                    .get_by_label_contains("すべての音符を選択")
                    .rect()
            } else {
                fixture
                    .shapes()
                    .into_iter()
                    .find_map(|shape| match shape {
                        Shape::Text(text) if text.galley.text() == "テンポと拍子" => {
                            Some(Rect::from_min_size(text.pos, text.galley.size()))
                        }
                        _ => None,
                    })
                    .expect("ウィンドウの題")
            }
            .center();
            fixture.press_frame(pos);
            fixture.assert_no_frame(&format!("{target}: 押した描画"));
        }
    }
}

#[test]
fn k4_pressing_another_slider_moves_the_frame() {
    let mut fixture = scene("f212-k4-other", Which::Volume);
    fixture.click_knob(Which::Volume);
    let volume = fixture.slider_value(Which::Volume);
    for which in [
        Which::Pan,
        Which::Rate,
        Which::ListVolume,
        Which::Modulation,
        Which::Timing,
        Which::Drift,
        Which::Volume,
    ] {
        let pos = fixture.knob_pos(which);
        fixture.press_frame(pos);
        fixture.assert_frame_on(which, "押した描画");
        fixture.release_frame(pos);
        fixture.harness.run();
        fixture.assert_frame_on(which, "離した後");
    }
    assert!((fixture.slider_value(Which::Volume) - volume).abs() < 0.5);
}

// ---- K5: 押したまま外で離す、ホイール ----

#[test]
fn k5_releasing_outside_the_slider_keeps_the_frame_in_every_frame() {
    for which in ALL {
        for offset in [-1.0, 2.0, 5.5, 50.0] {
            for vertical in [false, true] {
                let mut fixture = scene("f212-k5", which);
                let rect = fixture.slider_rect(which);
                // 端の 0.2 px 内側で押して、端から `offset` px 外 (負は内側) で離す
                let (from, to) = if vertical {
                    (
                        pos2(rect.center().x, rect.bottom() - 0.2),
                        pos2(rect.center().x, rect.bottom() + offset),
                    )
                } else {
                    (
                        pos2(rect.right() - 0.2, rect.center().y),
                        pos2(rect.right() + offset, rect.center().y),
                    )
                };
                let what = format!("{which:?} {offset} px (縦: {vertical})");
                fixture.press_frame(from);
                fixture.assert_frame_on(which, &format!("{what}: 押した"));
                fixture.frame_with(vec![Event::PointerMoved(to)]);
                fixture.assert_frame_on(which, &format!("{what}: 動かした"));
                fixture.release_frame(to);
                fixture.assert_frame_on(which, &format!("{what}: 離した"));
                fixture.harness.step();
                fixture.assert_frame_on(which, &format!("{what}: 次の描画"));
                fixture.harness.run();
                fixture.assert_frame_on(which, &format!("{what}: その後"));
                // 離した直後の矢印キーで、枠は隣へ移らない
                fixture.send_key(NONE, Key::ArrowUp);
                fixture.assert_frame_on(which, &format!("{what}: ↑"));
            }
        }
    }
}

#[test]
fn k5_the_wheel_keeps_the_frame() {
    for which in ALL {
        let mut fixture = scene("f212-k5-wheel", which);
        fixture.click_knob(which);
        let pos = fixture.blank_pos();
        fixture.hover(pos);
        fixture.lines(1.0, NONE);
        fixture.assert_frame_on(which, "ホイール");
    }
}

// ---- K6: ↑ / ↓ と Esc ----

#[test]
fn k6_up_and_down_move_the_pitch_and_keep_the_frame_and_escape_clears_both() {
    for which in ALL {
        let mut fixture = scene("f212-k6", which);
        fixture.click_knob(which);
        let value = fixture.slider_value(which);
        fixture.send_key(NONE, Key::ArrowUp);
        assert_eq!(
            note_of(&fixture, 1).center.manual,
            Some(Cents(6100.0)),
            "{which:?}: ↑"
        );
        fixture.assert_frame_on(which, "↑");
        assert_eq!(fixture.slider_value(which), value, "{which:?}: ↑ の値");
        fixture.send_key(NONE, Key::ArrowDown);
        assert_eq!(
            note_of(&fixture, 1).center.manual,
            Some(Cents(6000.0)),
            "{which:?}: ↓"
        );
        fixture.assert_frame_on(which, "↓");
        assert_eq!(fixture.slider_value(which), value, "{which:?}: ↓ の値");

        fixture.send_key(NONE, Key::Escape);
        fixture.assert_no_frame("Esc");
        assert_eq!(fixture.selected_note_ids(), ids(&[]), "{which:?}");
    }
}

#[test]
fn k6_arrows_in_the_press_frame_and_the_next_one_do_not_move_the_frame() {
    for which in ALL {
        for key in [Key::ArrowUp, Key::ArrowDown, LEFT, RIGHT] {
            for same_frame in [true, false] {
                let mut fixture = scene("f212-k6-first", which);
                let pos = fixture.knob_pos(which);
                let what = format!("{which:?} {key:?} (同じ描画: {same_frame})");
                if same_frame {
                    fixture.frame_with(vec![
                        Event::PointerMoved(pos),
                        button_event(pos, PointerButton::Primary, true),
                        key_event(NONE, key),
                    ]);
                } else {
                    fixture.press_frame(pos);
                    fixture.frame_with(vec![key_event(NONE, key)]);
                }
                fixture.assert_frame_on(which, &what);
                fixture.harness.step();
                fixture.assert_frame_on(which, &format!("{what}: 次の描画"));
                fixture.release_frame(pos);
                fixture.harness.run();
                fixture.assert_frame_on(which, &format!("{what}: 離した後"));
            }
        }
    }
}

#[test]
fn k6_tab_after_an_arrow_in_the_same_frame_still_moves_the_focus() {
    let mut fixture = scene("f212-k6-tab", Which::Volume);
    fixture.click_knob(Which::Volume);
    fixture.send_keys(&[(NONE, Key::ArrowUp), (NONE, Key::Tab)]);
    fixture.assert_no_frame("Tab で次の欄へ");
}

// ---- K7: 外れる ----

#[test]
fn k7_a_disabled_slider_loses_the_frame() {
    for which in [Which::Modulation, Which::Drift, Which::GuideModulation] {
        let mut fixture = scene("f212-k7-disabled", which);
        fixture.click_knob(which);
        fixture.assert_frame_on(which, "前提");
        fixture.select_notes_of(0, &[]);
        fixture.harness.run();
        fixture.assert_no_frame("無効");
        fixture.select_notes_of(0, &[1]);
        fixture.harness.run();
        fixture.assert_no_frame("有効に戻しても付かない");
        fixture.send_key(NONE, RIGHT);
        assert_eq!(timing_of(&fixture, 1), span(1010, 300), "{which:?}");
    }
}

/// スライダーを画面からなくして、戻す操作。 どちらもマウスを押さない経路。
#[derive(Debug, Clone, Copy)]
enum Removal {
    CollapseRow,
    HideSidePane,
    Guide,
    Detail,
    CloseGuideStage,
    RemoveTrack,
    ReplaceProject,
}

#[test]
fn k7_a_slider_that_leaves_the_screen_loses_the_frame() {
    for (which, removal) in [
        (Which::ListVolume, Removal::CollapseRow),
        (Which::Volume, Removal::HideSidePane),
        (Which::Rate, Removal::Guide),
        (Which::GuideModulation, Removal::Detail),
        (Which::GuideModulation, Removal::CloseGuideStage),
        (Which::Volume, Removal::RemoveTrack),
        // 一覧のスライダーは、差し替えの後も同じ場所にある
        (Which::ListVolume, Removal::ReplaceProject),
        (Which::Volume, Removal::ReplaceProject),
    ] {
        let mut fixture = scene("f212-k7-removed", which);
        fixture.click_knob(which);
        fixture.assert_frame_on(which, "前提");
        let what = format!("{which:?} {removal:?}");
        let id = fixture.track_id(0);
        match removal {
            Removal::CollapseRow => {
                fixture.harness.state_mut().toggle_collapsed_for_test(id);
                fixture.harness.run();
                fixture.assert_no_frame(&what);
                fixture.harness.state_mut().toggle_collapsed_for_test(id);
            }
            Removal::HideSidePane => {
                fixture.toggle_panel("右ペイン");
                fixture.assert_no_frame(&what);
                fixture.toggle_panel("右ペイン");
            }
            Removal::Guide | Removal::Detail => {
                let (away, back) = if matches!(removal, Removal::Guide) {
                    ("ガイド", "詳細")
                } else {
                    ("詳細", "ガイド")
                };
                fixture.press_button_without_pointer(away);
                fixture.assert_no_frame(&what);
                fixture.press_button_without_pointer(back);
            }
            Removal::CloseGuideStage => {
                fixture.press_button_without_pointer("⏵ ④ 書き出し");
                fixture.assert_no_frame(&what);
                fixture.press_button_without_pointer("⏵ ① 基本補正");
            }
            Removal::RemoveTrack => {
                fixture
                    .session_mut()
                    .apply(Command::RemoveTrack { track: id });
                fixture.harness.run();
                fixture.assert_no_frame(&what);
                fixture.session_mut().undo();
                fixture.harness.state_mut().select_track_for_test(id);
            }
            Removal::ReplaceProject => {
                fixture.replace_project();
                fixture.harness.run();
                fixture.assert_no_frame(&what);
                fixture.harness.state_mut().select_track_for_test(id);
            }
        }
        fixture.harness.run();
        fixture.assert_no_frame(&format!("{what}: 戻した後"));
    }
}

#[test]
fn k7_replacing_the_project_forgets_the_places_of_the_sliders() {
    let mut fixture = scene("f212-k7-forget", Which::Rate);
    assert!(!fixture.app().layout().sliders.is_empty(), "前提");
    fixture.replace_project();
    // 次の描画の入力処理は、描き直す前の位置を使うので、差し替えで空にする
    assert!(fixture.app().layout().sliders.is_empty());
}

#[test]
fn k7_showing_another_track_in_the_detail_removes_the_volume_and_pan_frames() {
    for which in [Which::Volume, Which::Pan] {
        let mut fixture = scene("f212-k7-track", which);
        let path = fixture.tmp.write("other.wav", &silent_wav(1, &[]));
        fixture.load(&path);
        let (first, second) = (fixture.track_id(0), fixture.track_id(1));
        assert_ne!(first, second);
        fixture.harness.state_mut().select_track_for_test(first);
        fixture.harness.run();
        fixture.click_knob(which);
        fixture.assert_frame_on(which, "前提");
        fixture.harness.state_mut().select_track_for_test(second);
        fixture.harness.run();
        fixture.assert_no_frame(&format!("{which:?}: 別のトラック"));
        let (volume, pan) = (fixture.track_at(1).volume_db, fixture.track_at(1).pan);
        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.track_at(1).volume_db, volume, "{which:?}");
        assert_eq!(fixture.track_at(1).pan, pan, "{which:?}");
    }
}

/// 「詳細」のインスペクターがスクロールする高さの場面。
pub(super) fn scrolling_scene(label: &str) -> Fixture {
    let mut fixture = lone(label);
    fixture.click_row(0);
    fixture.show_detail();
    fixture.select_notes_of(0, &[1]);
    fixture
}

impl Fixture {
    /// インスペクターを `points` px だけ下へスクロールする (負は上へ)。
    pub(super) fn scroll_inspector(&mut self, points: f32) {
        let top = must(self.app().layout().inspector, "inspector").left_top();
        self.hover(top + vec2(100.0, 40.0));
        self.pixels(points, NONE);
    }
}

#[test]
fn k7_scrolling_a_framed_slider_entirely_out_removes_the_frame() {
    for (visible, keeps) in [(1.0, true), (0.0, false)] {
        let mut fixture = scrolling_scene("f212-k7-scroll");
        fixture.click_knob(Which::Volume);
        let top = must(fixture.app().layout().inspector, "inspector").top();
        let out = fixture.slider_rect(Which::Volume).bottom() - top - visible;
        fixture.scroll_inspector(out);
        let bottom = fixture.slider_rect(Which::Volume).bottom();
        assert!(
            (bottom - top - visible).abs() < 0.6,
            "前提: 見えている高さ {visible}: {}",
            bottom - top
        );
        fixture.scroll_inspector(-out);
        if keeps {
            fixture.assert_frame_on(Which::Volume, "1 px 見えていた");
            fixture.send_key(NONE, RIGHT);
            assert_eq!(timing_of(&fixture, 1), None, "音符は動かない");
        } else {
            fixture.assert_no_frame("全部が隠れた");
            fixture.send_key(NONE, RIGHT);
            assert_eq!(timing_of(&fixture, 1), span(1010, 300), "音符が動く");
        }
    }
}

#[test]
fn k7_tab_into_a_hidden_slider_keeps_the_focus_and_the_next_tab_goes_on() {
    let mut fixture = scrolling_scene("f212-k7-tab-hidden");
    let top = must(fixture.app().layout().inspector, "inspector").top();
    let out = fixture.slider_rect(Which::Volume).bottom() - top + 4.0;
    let focused = |fixture: &Fixture| fixture.harness.ctx.memory(|memory| memory.focused());
    fixture.focus_field("名前");
    let name = focused(&fixture);
    fixture.scroll_inspector(out);
    let volume = must(
        fixture
            .app()
            .layout()
            .volume_slider
            .map(|slider| slider.rect),
        "volume_slider",
    );
    assert!(!volume.is_positive(), "前提: 全部が隠れている {volume:?}");
    fixture.harness.key_press(Key::Tab);
    fixture.harness.run();
    let id = fixture.app().layout().volume_slider.map(|slider| slider.id);
    assert_eq!(focused(&fixture), id, "隠れたスライダーへ移る");
    fixture.send_key(NONE, RIGHT);
    assert_eq!(
        timing_of(&fixture, 1),
        None,
        "見えていない間も音符は動かない"
    );
    assert_eq!(focused(&fixture), id, "枠は残る");
    fixture.harness.key_press(Key::Tab);
    fixture.harness.run();
    let next = focused(&fixture);
    assert!(
        next.is_some() && next != id && next != name,
        "次の Tab で先の部品へ進む: {next:?}"
    );
}

#[test]
fn k7_changing_the_selected_notes_keeps_the_scale_frame_until_none_is_left() {
    for which in [Which::Modulation, Which::Drift] {
        let mut fixture = Fixture::scale_fixture("f212-k7-notes", &[]);
        fixture.show_detail_with_room();
        fixture.select_notes_for_scale(&[1], None);
        fixture.click_knob(which);
        fixture.assert_frame_on(which, "前提");
        fixture.select_notes_for_scale(&[2], None);
        fixture.harness.run();
        assert_eq!(fixture.selected_note_ids(), BTreeSet::from([NoteId(2)]));
        fixture.assert_frame_on(which, "別の音符");
        fixture.select_notes_for_scale(&[], None);
        fixture.harness.run();
        fixture.assert_no_frame("0 個");
    }
}

#[test]
fn k6_escape_in_the_release_frame_removes_the_frame() {
    for which in [Which::Volume, Which::Rate] {
        let mut fixture = scene("f212-k6-escape-release", which);
        let pos = fixture.knob_pos(which);
        fixture.press_frame(pos);
        fixture.assert_frame_on(which, "前提");
        fixture.harness.input_mut().events.extend([
            key_event(NONE, Key::Escape),
            button_event(pos, PointerButton::Primary, false),
        ]);
        fixture.harness.step();
        fixture.harness.run();
        fixture.assert_no_frame("Esc と離すのが同じ描画");
    }
}

// ---- Space と Enter ----

#[test]
fn space_and_enter_change_neither_the_frame_nor_the_value() {
    // 描いた「dB」の文の数。 トラック一覧の音量の吹き出しは、これを 1 つ増やす
    let decibels = |fixture: &Fixture| {
        painted_shapes(&fixture.harness)
            .iter()
            .filter(
                |shape| matches!(shape, Shape::Text(text) if text.galley.text().ends_with(" dB")),
            )
            .count()
    };
    for which in ALL {
        let mut fixture = scene("f212-space", which);
        if which == Which::ListVolume {
            let before = decibels(&fixture);
            let pos = fixture.knob_pos(which);
            fixture.press_frame(pos);
            assert_eq!(
                decibels(&fixture),
                before + 1,
                "前提: 押す間は吹き出しが出る"
            );
            fixture.release_frame(pos);
            fixture.harness.run();
        }
        fixture.click_knob(which);
        let value = fixture.slider_value(which);
        let texts = decibels(&fixture);
        for key in [Key::Space, Key::Enter] {
            fixture.send_key(NONE, key);
            fixture.assert_frame_on(which, &format!("{key:?}"));
            assert_eq!(fixture.slider_value(which), value, "{which:?} {key:?}");
            assert_eq!(
                decibels(&fixture),
                texts,
                "{which:?} {key:?}: 吹き出しは出ない"
            );
        }
    }
}

// ---- 1 回の描画にたまった入力 ----

#[test]
fn inputs_piled_up_in_one_frame_work_in_their_order() {
    let mut fixture = scene("f212-pile", Which::Rate);
    fixture.click_knob(Which::Rate);
    let value = fixture.slider_value(Which::Rate);
    let blank = fixture.blank_pos();
    // →、外の押し、→: 1 つ目は枠のスライダー、2 つ目だけが音符を動かす
    fixture.frame_with(vec![
        key_event(NONE, RIGHT),
        Event::PointerMoved(blank),
        button_event(blank, PointerButton::Primary, true),
        button_event(blank, PointerButton::Primary, false),
        key_event(NONE, RIGHT),
    ]);
    fixture.harness.run_steps(3);
    assert_eq!(value, 50.0, "前提");
    assert_eq!(fixture.slider_value(Which::Rate), 51.0);
    assert_eq!(timing_of(&fixture, 1), span(1010, 300));
    fixture.assert_no_frame("外を押した");

    // 押し、離し、→、→: 2 つともスライダー
    let pos = fixture.knob_pos(Which::Rate);
    let value = fixture.slider_value(Which::Rate);
    // 押した位置の値になる。 つまみの位置は 50% から 4 px 以内なので、Alt を押して吸い付きを外す
    let with_alt = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::ALT,
    };
    fixture.frame_with(vec![
        Event::PointerMoved(pos),
        with_alt(true),
        with_alt(false),
        key_event(NONE, RIGHT),
        key_event(NONE, RIGHT),
    ]);
    fixture.harness.run_steps(3);
    assert_eq!(value, 51.0, "前提");
    assert_eq!(fixture.slider_value(Which::Rate), 53.0);
    assert_eq!(timing_of(&fixture, 1), span(1010, 300), "音符は動かない");
    fixture.assert_frame_on(Which::Rate, "たまった入力の後");

    // →、押し: 押す前の → は音符を動かす
    fixture.click_in_frames(blank);
    let pos = fixture.knob_pos(Which::Rate);
    let value = fixture.slider_value(Which::Rate);
    fixture.frame_with(vec![
        key_event(NONE, RIGHT),
        Event::PointerMoved(pos),
        button_event(pos, PointerButton::Primary, true),
        button_event(pos, PointerButton::Primary, false),
    ]);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.slider_value(Which::Rate), value);
    assert_eq!(timing_of(&fixture, 1), span(1020, 300));
}

// ---- 部品の縁の内側と外側 ----

/// 部品 `rect` の 4 辺から `distance` px の位置 (正は外側、負は内側)。 左右の辺は縦の中央、上下の辺は左から 30% の位置。
fn edge_points(rect: Rect, distance: f32) -> [(&'static str, Pos2); 4] {
    let x = rect.left() + rect.width() * 0.3;
    let y = rect.center().y;
    [
        ("左", pos2(rect.left() - distance, y)),
        ("右", pos2(rect.right() + distance, y)),
        ("上", pos2(x, rect.top() - distance)),
        ("下", pos2(x, rect.bottom() + distance)),
    ]
}

#[test]
fn k4_a_press_just_outside_a_slider_neither_moves_the_value_nor_frames_it() {
    for which in ALL {
        let mut fixture = scene("f212-edge-outside", which);
        let rect = fixture.slider_rect(which);
        let value = fixture.slider_value(which);
        for distance in [0.5, 1.0, 2.0, 4.0] {
            for (side, pos) in edge_points(rect, distance) {
                let what = format!("{which:?} {side}の {distance} px 外");
                fixture.press_frame(pos);
                assert_eq!(fixture.slider_value(which), value, "{what}: 押した描画");
                fixture.assert_no_frame(&what);
                fixture.release_frame(pos);
                fixture.harness.run();
                assert_eq!(fixture.slider_value(which), value, "{what}: 離した後");
                fixture.assert_no_frame(&what);
            }
        }
        // 外で押して、部品の上へ動かしても変わらない
        let [_, _, _, (_, below)] = edge_points(rect, 2.0);
        let inside = pos2(rect.left() + rect.width() * 0.8, rect.center().y);
        fixture.press_frame(below);
        fixture.frame_with(vec![Event::PointerMoved(inside)]);
        fixture.release_frame(inside);
        fixture.harness.run();
        assert_eq!(
            fixture.slider_value(which),
            value,
            "{which:?}: 外からのドラッグ"
        );
        fixture.assert_no_frame("外からのドラッグ");
    }
}

#[test]
fn k4_a_press_just_outside_a_framed_slider_removes_the_frame() {
    for which in ALL {
        for index in 0..4 {
            let mut fixture = scene("f215-edge-framed", which);
            fixture.click_knob(which);
            fixture.assert_frame_on(which, "前提");
            let value = fixture.slider_value(which);
            let (side, pos) = edge_points(fixture.slider_rect(which), 2.0)[index];
            fixture.press_frame(pos);
            fixture.assert_no_frame(&format!("{which:?} {side}の 2 px 外"));
            assert_eq!(fixture.slider_value(which), value, "{which:?} {side}");
        }
    }
}

#[test]
fn k4_a_press_just_inside_a_slider_moves_the_value_and_frames_it() {
    for which in ALL {
        for index in 0..4 {
            let mut fixture = scene("f212-edge-inside", which);
            let (side, pos) = edge_points(fixture.slider_rect(which), -0.5)[index];
            fixture.click_in_frames(pos);
            fixture.assert_frame_on(which, side);
            if which.is_percent() {
                let value = fixture.slider_value(which);
                match side {
                    "左" => assert_eq!(value, 0.0, "{which:?} {side}"),
                    "右" => assert_eq!(value, 100.0, "{which:?} {side}"),
                    _ => assert_ne!(value, 50.0, "{which:?} {side}"),
                }
            }
        }
    }
}

// ---- 1 回の描画にたまった入力 (Tab、離す、Esc) ----

#[test]
fn k6_a_tab_before_an_arrow_in_the_same_frame_still_moves_the_focus() {
    // `just_framed` は、押した次の描画 (矢印キーを止める設定が効く前)
    let framed = |just_framed: bool| {
        let mut fixture = scene("f212-tab-arrow", Which::Rate);
        if just_framed {
            let pos = fixture.knob_pos(Which::Rate);
            fixture.press_frame(pos);
        } else {
            fixture.click_knob(Which::Rate);
        }
        fixture
    };
    for tab_mods in [NONE, Modifiers::SHIFT] {
        for just_framed in [false, true] {
            // Tab だけを送ったときの移り先
            let mut only_tab = framed(just_framed);
            let slider = only_tab.focused();
            only_tab.send_key(tab_mods, Key::Tab);
            let expected = only_tab.focused();
            assert_ne!(expected, slider, "前提");
            for arrow in [RIGHT, Key::ArrowUp] {
                let what = format!("{tab_mods:?} Tab と {arrow:?}、押した直後: {just_framed}");
                let mut fixture = framed(just_framed);
                fixture.send_keys(&[(tab_mods, Key::Tab), (NONE, arrow)]);
                assert_eq!(fixture.focused(), expected, "{what}");
                assert_eq!(fixture.slider_value(Which::Rate), 50.0, "{what}");
                assert_eq!(timing_of(&fixture, 1), None, "{what}");
                let pitch = (arrow == Key::ArrowUp).then_some(Cents(6100.0));
                assert_eq!(note_of(&fixture, 1).center.manual, pitch, "{what}");
            }
        }
    }
}

#[test]
fn k4_a_release_and_a_press_outside_in_one_frame_remove_the_frame() {
    for which in [Which::Volume, Which::Rate] {
        let mut fixture = scene("f212-release-press", which);
        let pos = fixture.knob_pos(which);
        fixture.press_frame(pos);
        fixture.assert_frame_on(which, "前提");
        let blank = fixture.blank_pos();
        fixture.frame_with(vec![
            button_event(pos, PointerButton::Primary, false),
            Event::PointerMoved(blank),
            button_event(blank, PointerButton::Primary, true),
            button_event(blank, PointerButton::Primary, false),
        ]);
        fixture.assert_no_frame("同じ描画");
        fixture.harness.run();
        fixture.assert_no_frame("落ち着いた後");
        fixture.send_key(NONE, RIGHT);
        assert_eq!(timing_of(&fixture, 1), span(1010, 300), "{which:?}");
    }
}

#[test]
fn k5_a_press_and_a_release_just_outside_in_one_frame_frame_the_slider() {
    for which in ALL {
        let mut fixture = scene("f212-one-frame-drag", which);
        let rect = fixture.slider_rect(which);
        let x = fixture.knob_pos(which).x;
        let inside = pos2(x, rect.bottom() - 0.2);
        let outside = pos2(x, rect.bottom() + 5.4);
        fixture.frame_with(vec![
            Event::PointerMoved(inside),
            button_event(inside, PointerButton::Primary, true),
            Event::PointerMoved(outside),
            button_event(outside, PointerButton::Primary, false),
        ]);
        fixture.assert_frame_on(which, "同じ描画");
        fixture.harness.run();
        fixture.assert_frame_on(which, "落ち着いた後");
    }
}

#[test]
fn k6_escape_in_the_frame_of_a_click_works_in_the_order_of_the_events() {
    for which in [Which::Volume, Which::Rate] {
        let mut fixture = scene("f212-click-escape", which);
        let pos = fixture.knob_pos(which);
        let value = fixture.slider_value(which);
        let click = [
            Event::PointerMoved(pos),
            button_event(pos, PointerButton::Primary, true),
            button_event(pos, PointerButton::Primary, false),
        ];
        // 押す、離す、Esc: 枠は外れる
        let mut events = click.to_vec();
        events.push(key_event(NONE, Key::Escape));
        fixture.frame_with(events);
        fixture.harness.run();
        fixture.assert_no_frame("押す、離す、Esc");
        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.slider_value(which), value, "{which:?}");
        // Esc、押す、離す: 枠が付く
        let mut events = vec![key_event(NONE, Key::Escape)];
        events.extend(click);
        fixture.frame_with(events);
        fixture.harness.run();
        fixture.assert_frame_on(which, "Esc、押す、離す");
    }
}

// ---- f219 L2: 全部が隠れた揺れとふらつき ----

const SCALES: [Which; 3] = [Which::Modulation, Which::Drift, Which::GuideModulation];

impl Fixture {
    /// `which` (揺れかふらつき) のスライダーの、上の端から `visible` px だけが見える高さにする (負なら、全部が下に隠れて
    /// 端から離れる)。 「詳細」は「音符」の欄の下の端で、ガイドは領域の下の端で切る。
    fn cut_scale_slider(&mut self, which: Which, visible: f32) {
        if which == Which::GuideModulation {
            let top = self.slider_rect(which).top() - self.guide_area().top();
            self.fit_guide_height(top + visible);
        } else {
            // 中身が 200 px のときは、「音符」の欄が中身の上端から始まる
            self.fit_side_content_height(200.0);
            let top = self.slider_rect(which).top() - self.inspector_rect().top();
            self.fit_side_content_height(top + visible);
        }
    }

    /// 全部が見えている `which` のスライダーの識別子。
    #[track_caller]
    fn scale_slider_id(&self, which: Which) -> egui::Id {
        let center = self.slider_rect(which).center();
        let found = self
            .app()
            .layout()
            .sliders
            .iter()
            .find(|slider| slider.visible.contains(center));
        assert!(found.is_some(), "{which:?} のスライダーを描いている");
        found.map_or(egui::Id::NULL, |slider| slider.id)
    }

    /// 描いたスライダー `id` の見えている部分。 描いていなければ失敗する。
    #[track_caller]
    fn visible_part_of(&self, id: egui::Id) -> Rect {
        let found = self
            .app()
            .layout()
            .sliders
            .iter()
            .find(|slider| slider.id == id);
        assert!(found.is_some(), "描いたスライダー {id:?} がある");
        found.map_or(Rect::NOTHING, |slider| slider.visible)
    }
}

#[test]
fn f219_l2_tab_into_a_hidden_scale_slider_keeps_the_frame() {
    for which in SCALES {
        let mut fixture = scene("f219-l2-tab", which);
        let id = fixture.scale_slider_id(which);
        let size = fixture.size;
        fixture.cut_scale_slider(which, -4.0);
        assert!(
            !fixture.visible_part_of(id).is_positive(),
            "前提: {which:?} が隠れている"
        );
        for _ in 0..80 {
            if fixture.focused() == Some(id) {
                break;
            }
            fixture.harness.key_press(Key::Tab);
            fixture.harness.run();
        }
        assert_eq!(fixture.focused(), Some(id), "{which:?}: Tab で移る");
        let value = fixture.slider_value(which);
        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.slider_value(which), value, "{which:?}: 値");
        assert_eq!(timing_of(&fixture, 1), None, "{which:?}: 音符");
        assert_eq!(fixture.focused(), Some(id), "{which:?}: 枠は残る");
        fixture.size = size;
        fixture.harness.set_size(size);
        fixture.harness.run();
        fixture.assert_frame_on(which, "見える高さに戻した後");
    }
}

#[test]
fn f219_l2_cutting_a_framed_scale_slider_entirely_out_removes_the_frame() {
    for which in SCALES {
        for (visible, keeps) in [(1.0, true), (0.0, false)] {
            let what = format!("{which:?}: 見えている高さ {visible}");
            let mut fixture = scene("f219-l2-cut", which);
            fixture.click_knob(which);
            fixture.assert_frame_on(which, "前提");
            let id = fixture.scale_slider_id(which);
            let size = fixture.size;
            fixture.cut_scale_slider(which, visible);
            assert_eq!(fixture.focused() == Some(id), keeps, "{what}");
            // 切った高さが狙いどおりで、全部が隠れても描いたスライダーに残る
            let shown = fixture.visible_part_of(id);
            assert!((shown.height() - visible).abs() < 0.01, "{what}: {shown:?}");
            fixture.size = size;
            fixture.harness.set_size(size);
            fixture.harness.run();
            if keeps {
                fixture.assert_frame_on(which, &what);
            } else {
                fixture.assert_no_frame(&what);
            }
        }
    }
}

#[test]
fn f219_l2_a_press_moves_a_scale_slider_only_where_some_of_it_is_shown() {
    for which in SCALES {
        let mut fixture = scene("f219-l2-press", which);
        let value_of = |fixture: &Fixture| {
            let note = note_of(fixture, 1);
            match which {
                Which::Drift => note.drift_scale.manual,
                _ => note.modulation_scale.manual,
            }
        };
        let id = fixture.scale_slider_id(which);
        // 見える高さ 0: 端の線の上も、隠れた所も、押しを受けない
        fixture.cut_scale_slider(which, 0.0);
        let rect = fixture.slider_rect(which);
        // 値が動く範囲 (両端から 8 px 内側) の 4 分の 3 が 150%
        let x = rect.left() + 8.0 + (rect.width() - 16.0) * 0.75;
        for y in [rect.top(), rect.center().y] {
            fixture.press_frame(pos2(x, y));
            fixture.release_frame(pos2(x, y));
            fixture.harness.run();
            assert_eq!(value_of(&fixture), None, "{which:?}: y = {y}");
            assert_ne!(fixture.focused(), Some(id), "{which:?}: 枠は付かない");
        }
        // 見える高さ 1 px: その中を押すと効く
        fixture.cut_scale_slider(which, 1.0);
        let rect = fixture.slider_rect(which);
        let pos = pos2(x, rect.top() + 0.5);
        fixture.press_frame(pos);
        fixture.release_frame(pos);
        fixture.harness.run();
        assert_eq!(value_of(&fixture), Some(1.5), "{which:?}: 見える部分");
        assert_eq!(fixture.focused(), Some(id), "{which:?}: 枠が付く");
    }
}
