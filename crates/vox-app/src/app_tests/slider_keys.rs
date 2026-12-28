//! スライダーの ← / → で値を変える (feature doc f212 の検証項目 K1・K7・K9〜K11・K15)。
//!
//! 対象のスライダーと場面、枠の見つけ方は `slider_focus` と同じ。 ← / → が音符を動かさないことと、修飾キー付きで何も
//! しないこと (K3) は `slider_focus` で確かめる。

use egui::accesskit::Role;
use egui::{Key, PointerButton, Rect, pos2};
use vox_core::{Command, NoteId, NoteScaleKind, TrackRole};

use super::playback_paging::button_event;
use super::slider_focus::{ALL, LEFT, NONE, RIGHT, Which, key_event, scene, scrolling_scene};
use super::timing_drag::timing_of;
use super::*;

/// ← / → で値が変わるたびに、履歴が 1 つ増えるスライダー (補正率とタイミングの強さを除く)。
const WITH_HISTORY: [Which; 6] = [
    Which::Volume,
    Which::Pan,
    Which::Modulation,
    Which::Drift,
    Which::ListVolume,
    Which::GuideModulation,
];

impl Fixture {
    /// スライダー `which` の値を `value` (読み上げの値) にする。 揺れとふらつきは、音符 1 の手動値にする。
    #[track_caller]
    fn set_slider(&mut self, which: Which, value: f64) {
        let track = self.track_id(0);
        let scale = |kind| Command::SetNoteScale {
            track,
            kind,
            notes: vec![NoteId(1)],
            scale: value / 100.0,
        };
        let command = match which {
            Which::Volume | Which::ListVolume => Command::SetVolume { track, db: value },
            Which::Pan => Command::SetPan { track, pan: value },
            Which::Modulation | Which::GuideModulation => scale(NoteScaleKind::Modulation),
            Which::Drift => scale(NoteScaleKind::Drift),
            Which::Rate | Which::Timing => {
                self.harness
                    .get_by_role_and_label(Role::Slider, which.label())
                    .set_value_accesskit(value);
                self.harness.run();
                return;
            }
        };
        self.session_mut().apply(command);
        self.harness.run();
    }

    /// 音符 `id` の揺れの倍率の有効値 (%)。
    #[track_caller]
    fn modulation_percent_of(&self, id: u64) -> f64 {
        (super::timing_drag::note_of(self, id)
            .modulation_scale
            .effective()
            * 100.0)
            .round()
    }

    /// 描画せずに、スライダー `which` にフォーカスを置く (Tab で移ったのと同じ)。 次の描画の入力の時点でフォーカスがある。
    #[track_caller]
    fn focus_without_drawing(&mut self, which: Which) {
        let center = self.slider_rect(which).center();
        let id = self
            .app()
            .layout()
            .sliders
            .iter()
            .find(|slider| slider.visible.contains(center))
            .map(|slider| slider.id)
            .expect("スライダー");
        self.harness
            .ctx
            .memory_mut(|memory| memory.request_focus(id));
    }

    /// 1 回の描画に `events` を入れ、決まった回数だけ描く。
    fn send_events(&mut self, events: Vec<Event>) {
        self.frame_with(events);
        self.harness.run_steps(3);
    }
}

/// 値を入れる中ほどの値と、そこから → と ← を 1 回押した値。
fn middle_steps(which: Which) -> (f64, f64, f64) {
    match which {
        Which::Volume | Which::ListVolume => (-3.0, -2.5, -3.5),
        Which::Pan => (0.0, 0.05, -0.05),
        Which::Modulation | Which::Drift | Which::GuideModulation => (100.0, 101.0, 99.0),
        Which::Rate | Which::Timing => (50.0, 51.0, 49.0),
    }
}

/// 範囲の上端、そこから ← の値、下端、そこから → の値。
fn end_steps(which: Which) -> (f64, f64, f64, f64) {
    match which {
        Which::Volume | Which::ListVolume => (6.0, 5.5, -60.0, -59.5),
        Which::Pan => (1.0, 0.95, -1.0, -0.95),
        Which::Modulation | Which::Drift | Which::GuideModulation => (200.0, 199.0, 0.0, 1.0),
        Which::Rate | Which::Timing => (100.0, 99.0, 0.0, 1.0),
    }
}

// ---- K1: すべてのスライダーが ← / → で動く ----

#[test]
fn k1_left_and_right_step_every_slider() {
    for which in ALL {
        for by in ["クリック", "Tab"] {
            let mut fixture = scene("f212-keys-k1", which);
            if by == "クリック" {
                fixture.click_knob(which);
            } else {
                fixture.focus_without_drawing(which);
                fixture.harness.run();
            }
            let (start, up, down) = middle_steps(which);
            fixture.set_slider(which, start);
            let what = format!("{which:?} {by}");
            fixture.send_key(NONE, RIGHT);
            assert_eq!(fixture.slider_value(which), up, "{what}: →");
            fixture.send_key(NONE, LEFT);
            assert_eq!(fixture.slider_value(which), start, "{what}: ← で戻る");
            fixture.send_key(NONE, LEFT);
            assert_eq!(fixture.slider_value(which), down, "{what}: ←");
            fixture.assert_frame_on(which, &what);
            assert_eq!(timing_of(&fixture, 1), None, "{what}: 音符は動かない");
        }
    }
}

#[test]
fn k8_a_value_between_the_steps_moves_to_the_next_step() {
    for (which, from, key, expected) in [
        (Which::Volume, -3.2, RIGHT, -3.0),
        (Which::Volume, -3.2, LEFT, -3.5),
        (Which::ListVolume, -3.2, RIGHT, -3.0),
        (Which::Pan, 0.07, RIGHT, 0.1),
        (Which::Pan, 0.07, LEFT, 0.05),
    ] {
        let mut fixture = scene("f212-keys-k8", which);
        fixture.click_knob(which);
        fixture.set_slider(which, from);
        fixture.send_key(NONE, key);
        assert_eq!(
            fixture.slider_value(which),
            expected,
            "{which:?} {from} {key:?}"
        );
    }
}

// ---- K7: 外れた後と、選択が変わった後 ----

#[test]
fn k7_after_the_frame_is_gone_the_arrows_leave_the_value() {
    for which in [
        Which::Volume,
        Which::ListVolume,
        Which::Modulation,
        Which::Rate,
    ] {
        for removal in ["Esc", "外の押し", "Tab"] {
            let mut fixture = scene("f212-keys-k7-gone", which);
            fixture.click_knob(which);
            let value = fixture.slider_value(which);
            match removal {
                "Esc" => fixture.send_key(NONE, Key::Escape),
                "外の押し" => {
                    let blank = fixture.blank_pos();
                    fixture.click_at(blank);
                }
                _ => fixture.send_key(NONE, Key::Tab),
            }
            // Tab は次の部品 (ほかのスライダーのこともある) へ移るので、見るのは元のスライダーの値
            fixture.send_key(NONE, RIGHT);
            assert_eq!(fixture.slider_value(which), value, "{which:?} {removal}");
        }
    }
}

#[test]
fn k7_the_scale_arrows_act_on_the_current_selection() {
    let mut fixture = Fixture::scale_fixture("f212-keys-k7-selection", &[(1, Some(0.8), None)]);
    fixture.show_detail_with_room();
    fixture.select_notes_for_scale(&[1], None);
    fixture.click_knob(Which::Modulation);
    fixture.set_slider(Which::Modulation, 80.0);
    fixture.select_notes_for_scale(&[2], None);
    fixture.harness.run();
    fixture.send_key(NONE, RIGHT);
    assert_eq!(fixture.modulation_percent_of(2), 101.0);
    assert_eq!(fixture.modulation_percent_of(1), 80.0, "前に選んでいた音符");
}

#[test]
fn k7_the_arrows_leave_a_hidden_slider_reached_by_tab() {
    let mut fixture = scrolling_scene("f212-keys-k7-hidden");
    let top = must(fixture.app().layout().inspector, "inspector").top();
    let out = fixture.slider_rect(Which::Volume).bottom() - top + 4.0;
    fixture.focus_field("名前");
    fixture.scroll_inspector(out);
    fixture.send_key(NONE, Key::Tab);
    let volume = fixture.app().layout().volume_slider.expect("volume_slider");
    assert!(!volume.rect.is_positive(), "前提: 全部が隠れている");
    assert_eq!(
        fixture.harness.ctx.memory(|memory| memory.focused()),
        Some(volume.id),
        "前提: 隠れたスライダーへ移る"
    );
    let db = fixture.track_at(0).volume_db;
    let history = fixture.history();
    fixture.send_key(NONE, RIGHT);
    fixture.send_key(NONE, LEFT);
    fixture.send_key(NONE, LEFT);
    assert_eq!(fixture.track_at(0).volume_db, db);
    assert_eq!(fixture.history(), history);
}

#[test]
fn k7_the_arrows_leave_a_hidden_percent_slider() {
    let mut fixture = scene("f212-keys-k7-hidden-rate", Which::Rate);
    let center = fixture.slider_rect(Which::Rate).center();
    let target = fixture
        .app()
        .layout()
        .sliders
        .iter()
        .find(|slider| slider.visible.contains(center))
        .map(|slider| slider.target)
        .expect("補正率のスライダー");
    let size = vec2(fixture.size.x, 120.0);
    fixture.harness.set_size(size);
    fixture.harness.run();
    let hidden = *fixture
        .app()
        .layout()
        .sliders
        .iter()
        .find(|slider| slider.target == target)
        .expect("描いている");
    assert!(!hidden.visible.is_positive(), "前提: 全部が隠れている");
    let id = hidden.id;
    fixture
        .harness
        .ctx
        .memory_mut(|memory| memory.request_focus(id));
    fixture.harness.run();
    assert_eq!(
        fixture.harness.ctx.memory(|memory| memory.focused()),
        Some(id),
        "前提: フォーカスがある"
    );
    let value = fixture.slider_value(Which::Rate);
    fixture.send_key(NONE, RIGHT);
    assert_eq!(fixture.slider_value(Which::Rate), value);
}

// ---- K9: 1% ずつ、選んだすべての音符 ----

#[test]
fn k9_percent_sliders_do_not_snap_to_the_base_value() {
    for (which, start, first, second) in [
        (Which::Rate, 49.0, 50.0, 51.0),
        (Which::Timing, 49.0, 50.0, 51.0),
        (Which::Modulation, 99.0, 100.0, 101.0),
        (Which::Drift, 99.0, 100.0, 101.0),
    ] {
        let mut fixture = scene("f212-keys-k9-snap", which);
        fixture.click_knob(which);
        fixture.set_slider(which, start);
        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.slider_value(which), first, "{which:?}");
        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.slider_value(which), second, "{which:?}");
    }
}

#[test]
fn k9_every_selected_note_gets_the_value_stepped_from_the_reference() {
    let mut fixture = Fixture::scale_fixture(
        "f212-keys-k9-notes",
        &[(1, Some(0.8), None), (2, Some(1.2), None)],
    );
    fixture.show_detail_with_room();
    fixture.select_notes_for_scale(&[1], None);
    fixture.click_knob(Which::Modulation);
    fixture.set_slider(Which::Modulation, 80.0);
    fixture.select_notes_for_scale(&[1, 2, 3], Some(1));
    fixture.harness.run();
    assert_eq!(
        [1, 2, 3].map(|id| fixture.modulation_percent_of(id)),
        [80.0, 120.0, 100.0],
        "前提"
    );
    let history = fixture.history();
    fixture.send_key(NONE, RIGHT);
    assert_eq!(
        [1, 2, 3].map(|id| fixture.modulation_percent_of(id)),
        [81.0, 81.0, 81.0]
    );
    assert_eq!(fixture.history(), history + 1, "1 回の操作");
}

#[test]
fn k9_a_reference_at_the_end_still_aligns_the_other_notes() {
    let mut fixture = Fixture::scale_fixture("f212-keys-k9-end", &[(1, Some(2.0), None)]);
    fixture.show_detail_with_room();
    fixture.select_notes_for_scale(&[1], None);
    fixture.click_knob(Which::Modulation);
    fixture.set_slider(Which::Modulation, 200.0);
    fixture.select_notes_for_scale(&[1, 2], Some(1));
    fixture.harness.run();
    let history = fixture.history();
    fixture.send_key(NONE, RIGHT);
    assert_eq!(
        [1, 2].map(|id| fixture.modulation_percent_of(id)),
        [200.0, 200.0]
    );
    assert_eq!(fixture.history(), history + 1);
}

// ---- K10: 範囲の端 ----

#[test]
fn k10_every_slider_stops_at_both_ends_and_moves_back() {
    for which in ALL {
        let mut fixture = scene("f212-keys-k10", which);
        fixture.click_knob(which);
        let (max, below_max, min, above_min) = end_steps(which);
        for (end, outward, inward, back) in
            [(max, RIGHT, LEFT, below_max), (min, LEFT, RIGHT, above_min)]
        {
            fixture.set_slider(which, end);
            let history = fixture.history();
            fixture.send_key(NONE, outward);
            assert_eq!(fixture.slider_value(which), end, "{which:?}: 端 {end}");
            assert_eq!(fixture.history(), history, "{which:?}: 端では増えない");
            fixture.send_key(NONE, inward);
            assert_eq!(
                fixture.slider_value(which),
                back,
                "{which:?}: {end} から戻る"
            );
        }
    }
}

// ---- K11: 「元に戻す」 ----

/// 押し続けの繰り返しの押下。
fn repeat_event(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: true,
        modifiers: NONE,
    }
}

#[test]
fn k11_every_press_is_one_step_of_the_history() {
    for which in WITH_HISTORY {
        for gather in ["別々の描画", "1 回の描画"] {
            let mut fixture = scene("f212-keys-k11", which);
            fixture.click_knob(which);
            let (start, up, _) = middle_steps(which);
            fixture.set_slider(which, start);
            let history = fixture.history();
            let events = [
                key_event(NONE, RIGHT),
                repeat_event(RIGHT),
                repeat_event(RIGHT),
            ];
            if gather == "別々の描画" {
                for event in events {
                    fixture.send_events(vec![event]);
                }
            } else {
                fixture.send_events(events.to_vec());
            }
            let what = format!("{which:?} {gather}");
            assert_eq!(fixture.history(), history + 3, "{what}");
            let after = fixture.slider_value(which);
            fixture.ctrl_z();
            fixture.ctrl_z();
            assert_eq!(
                fixture.slider_value(which),
                up,
                "{what}: 2 回戻すと 1 刻み分"
            );
            fixture.ctrl_z();
            assert_eq!(fixture.slider_value(which), start, "{what}: 3 回戻すと元");
            assert!(after > up, "{what}: {after}");
        }
    }
}

#[test]
fn k11_the_percent_sliders_add_no_history() {
    for which in [Which::Rate, Which::Timing] {
        let mut fixture = scene("f212-keys-k11-percent", which);
        fixture.click_knob(which);
        let history = fixture.history();
        fixture.send_keys(&[(NONE, RIGHT), (NONE, RIGHT), (NONE, RIGHT)]);
        assert_eq!(fixture.history(), history, "{which:?}");
    }
}

#[test]
fn k11_a_pending_field_is_committed_first_as_its_own_step() {
    // (対象、押した後の音量、増える履歴)
    for (which, volume, steps) in [(Which::Volume, -9.5, 2), (Which::Rate, -10.0, 1)] {
        let mut fixture = scene("f212-keys-k11-pending", which);
        fixture.set_slider(Which::Volume, -3.0);
        fixture.replace_text("音量", "-10");
        let history = fixture.history();
        assert_eq!(fixture.track_at(0).volume_db, -3.0, "前提: 確定していない");
        fixture.focus_without_drawing(which);
        fixture.send_events(vec![key_event(NONE, RIGHT)]);
        assert_eq!(fixture.track_at(0).volume_db, volume, "{which:?}");
        assert_eq!(fixture.history(), history + steps, "{which:?}");
    }
}

// ---- 1 回の描画にたまった押しと ← / → ----

/// スライダー `which` の部品の左端か右端の内側 (値は下端か上端になる)。
fn end_pos(fixture: &Fixture, which: Which, right: bool) -> Pos2 {
    let rect: Rect = fixture.slider_rect(which);
    let x = if right {
        rect.right() - 1.0
    } else {
        rect.left() + 1.0
    };
    pos2(x, rect.center().y)
}

#[test]
fn an_arrow_after_a_click_in_the_same_frame_steps_from_the_clicked_value() {
    for which in ALL {
        for right in [false, true] {
            for split in [false, true] {
                // 補正率とタイミングの強さの `egui::Slider` は、押して離すのが 1 回の描画に収まるクリックでは
                // 値が変わらないので、押しを前の描画に分けた場合だけを見る
                if !split && matches!(which, Which::Rate | Which::Timing) {
                    continue;
                }
                let mut fixture = scene("f212-keys-click", which);
                let (start, _, _) = middle_steps(which);
                fixture.set_slider(which, start);
                let (max, below_max, min, above_min) = end_steps(which);
                let (key, expected) = if right {
                    (LEFT, below_max)
                } else {
                    (RIGHT, above_min)
                };
                let pos = end_pos(&fixture, which, right);
                let press = vec![
                    Event::PointerMoved(pos),
                    button_event(pos, PointerButton::Primary, true),
                ];
                let rest = vec![
                    button_event(pos, PointerButton::Primary, false),
                    key_event(NONE, key),
                ];
                if split {
                    fixture.frame_with(press);
                    fixture.send_events(rest);
                } else {
                    fixture.send_events(press.into_iter().chain(rest).collect());
                }
                let what =
                    format!("{which:?} 右端: {right}、押しは前の描画: {split} ({min}〜{max})");
                assert_eq!(fixture.slider_value(which), expected, "{what}");
                fixture.assert_frame_on(which, &what);
            }
        }
    }
}

#[test]
fn an_arrow_while_the_button_is_down_in_the_same_frame_is_dropped() {
    for which in ALL {
        let mut fixture = scene("f212-keys-held-frame", which);
        let (start, _, _) = middle_steps(which);
        fixture.set_slider(which, start);
        let history = fixture.history();
        let (max, _, _, _) = end_steps(which);
        let pos = end_pos(&fixture, which, true);
        fixture.send_events(vec![
            Event::PointerMoved(pos),
            button_event(pos, PointerButton::Primary, true),
            key_event(NONE, LEFT),
        ]);
        fixture.send_events(vec![button_event(pos, PointerButton::Primary, false)]);
        assert_eq!(fixture.slider_value(which), max, "{which:?}");
        let steps = usize::from(WITH_HISTORY.contains(&which));
        assert_eq!(
            fixture.history(),
            history + steps,
            "{which:?}: 押しの 1 回だけ"
        );
    }
}

#[test]
fn an_arrow_between_a_press_and_a_release_in_one_frame_is_dropped() {
    let mut fixture = scene("f212-keys-held-one", Which::Volume);
    fixture.set_slider(Which::Volume, -3.0);
    let history = fixture.history();
    let pos = end_pos(&fixture, Which::Volume, true);
    fixture.send_events(vec![
        Event::PointerMoved(pos),
        button_event(pos, PointerButton::Primary, true),
        key_event(NONE, LEFT),
        button_event(pos, PointerButton::Primary, false),
    ]);
    assert_eq!(fixture.track_at(0).volume_db, 6.0);
    assert_eq!(fixture.history(), history + 1, "押しの 1 回だけ");
}

#[test]
fn an_arrow_before_a_press_in_the_same_frame_still_applies() {
    let mut fixture = scene("f212-keys-arrow-press", Which::Volume);
    fixture.click_knob(Which::Volume);
    fixture.set_slider(Which::Volume, -3.0);
    let blank = fixture.blank_pos();
    fixture.send_events(vec![
        key_event(NONE, RIGHT),
        Event::PointerMoved(blank),
        button_event(blank, PointerButton::Primary, true),
    ]);
    assert_eq!(fixture.track_at(0).volume_db, -2.5);
}

// ---- K15: 効かない場面 ----

/// ← / → を止める場面のうち、ポップアップとダイアログ。
#[derive(Debug, Clone, Copy)]
enum Blocker {
    FileMenu,
    KeyList,
}

#[test]
fn k15_arrows_do_nothing_while_a_popup_is_open() {
    for which in [Which::Volume, Which::Rate, Which::Modulation] {
        for blocker in [Blocker::FileMenu, Blocker::KeyList] {
            let mut fixture = scene("f212-keys-k15-popup", which);
            let value = fixture.slider_value(which);
            let history = fixture.history();
            match blocker {
                Blocker::FileMenu => fixture.click_menu("ファイル"),
                Blocker::KeyList => {
                    fixture.toolbar_key_node().expect("キーの選択").click();
                    fixture.harness.run_steps(3);
                }
            }
            let what = format!("{which:?} {blocker:?}");
            assert!(
                egui::Popup::is_any_open(&fixture.harness.ctx),
                "{what}: 前提"
            );
            fixture.focus_without_drawing(which);
            fixture.send_events(vec![key_event(NONE, RIGHT)]);
            assert_eq!(fixture.slider_value(which), value, "{what}");
            fixture.send_key(NONE, Key::Escape);
            assert!(!egui::Popup::is_any_open(&fixture.harness.ctx), "{what}");
            assert_eq!(fixture.slider_value(which), value, "{what}: 閉じた後");
            assert_eq!(fixture.history(), history, "{what}");
        }
    }
}

#[test]
fn k15_arrows_do_nothing_while_a_confirm_dialog_is_shown() {
    for which in [Which::Volume, Which::Rate, Which::Modulation] {
        let mut fixture = scene("f212-keys-k15-confirm", which);
        fixture.click_knob(which);
        let value = fixture.slider_value(which);
        let history = fixture.history();
        // 閉じる要求と同じ描画の → (確認の画面が出る描画で、枠はまだある)
        fixture.push_close();
        fixture.send_events(vec![key_event(NONE, RIGHT)]);
        assert!(fixture.has_label("キャンセル"), "{which:?}: 前提");
        assert_eq!(fixture.slider_value(which), value, "{which:?}: 出る描画");
        fixture.focus_without_drawing(which);
        fixture.send_events(vec![key_event(NONE, RIGHT)]);
        assert_eq!(fixture.slider_value(which), value, "{which:?}: 出ている間");
        fixture.click_label("キャンセル");
        fixture.harness.run_steps(3);
        assert!(!fixture.has_label("キャンセル"), "{which:?}");
        assert_eq!(fixture.slider_value(which), value, "{which:?}: 閉じた後");
        assert_eq!(fixture.history(), history, "{which:?}");
    }
}

#[test]
fn k15_arrows_do_nothing_while_any_button_is_held() {
    for which in [Which::Volume, Which::Rate, Which::Modulation] {
        for button in [
            PointerButton::Primary,
            PointerButton::Secondary,
            PointerButton::Middle,
        ] {
            let mut fixture = scene("f212-keys-k15-held", which);
            let value = fixture.slider_value(which);
            let history = fixture.history();
            let blank = fixture.blank_pos();
            fixture.send_events(vec![
                Event::PointerMoved(blank),
                button_event(blank, button, true),
            ]);
            fixture.focus_without_drawing(which);
            fixture.send_events(vec![key_event(NONE, RIGHT)]);
            let what = format!("{which:?} {button:?}");
            assert_eq!(fixture.slider_value(which), value, "{what}");
            fixture.send_events(vec![button_event(blank, button, false)]);
            assert_eq!(fixture.slider_value(which), value, "{what}: 離した後");
            assert_eq!(fixture.history(), history, "{what}");
        }
    }
}

#[test]
fn k15_arrows_do_nothing_during_the_slider_s_own_press_and_drag() {
    for which in ALL {
        for drag in [0.0, 30.0] {
            let mut fixture = scene("f212-keys-k15-drag", which);
            let (start, _, _) = middle_steps(which);
            fixture.set_slider(which, start);
            let history = fixture.history();
            let pos = end_pos(&fixture, which, false);
            fixture.press_frame(pos);
            let to = pos + vec2(drag, 0.0);
            fixture.send_events(vec![Event::PointerMoved(to)]);
            let pressed = fixture.slider_value(which);
            let what = format!("{which:?} {drag} px");
            fixture.send_events(vec![key_event(NONE, RIGHT)]);
            assert_eq!(fixture.slider_value(which), pressed, "{what}");
            fixture.release_frame(to);
            fixture.harness.run_steps(3);
            // 動かさずに離したクリックは、離した時点で押した位置 (下端) の値になる
            let (_, _, min, _) = end_steps(which);
            let expected = if drag == 0.0 { min } else { pressed };
            assert_eq!(fixture.slider_value(which), expected, "{what}: 離した後");
            let steps = usize::from(WITH_HISTORY.contains(&which));
            assert_eq!(
                fixture.history(),
                history + steps,
                "{what}: 押しの 1 回だけ"
            );
        }
    }
}

#[test]
fn k15_arrows_do_nothing_during_a_lane_drag() {
    for which in [Which::Volume, Which::Rate, Which::Modulation] {
        let mut fixture = scene("f212-keys-k15-lane", which);
        let value = fixture.slider_value(which);
        let from = fixture.lanes_pos(40.0, 20.0);
        fixture.send_events(vec![
            Event::PointerMoved(from),
            button_event(from, PointerButton::Primary, true),
        ]);
        let to = from + vec2(20.0, 0.0);
        fixture.send_events(vec![Event::PointerMoved(to)]);
        assert!(fixture.session().in_transaction(), "{which:?}: 前提");
        fixture.focus_without_drawing(which);
        fixture.send_events(vec![key_event(NONE, RIGHT)]);
        assert_eq!(fixture.slider_value(which), value, "{which:?}");
        fixture.send_events(vec![button_event(to, PointerButton::Primary, false)]);
        assert_eq!(fixture.slider_value(which), value, "{which:?}: 離した後");
    }
}

#[test]
fn k15_arrows_do_nothing_while_a_transaction_is_open() {
    for which in [Which::Volume, Which::Pan, Which::Rate, Which::Modulation] {
        let mut fixture = scene("f212-keys-k15-transaction", which);
        fixture.click_knob(which);
        let value = fixture.slider_value(which);
        let history = fixture.history();
        assert!(fixture.session_mut().begin_transaction());
        fixture.send_key(NONE, RIGHT);
        assert_eq!(fixture.slider_value(which), value, "{which:?}");
        fixture.session_mut().commit_transaction();
        fixture.harness.run();
        assert_eq!(fixture.slider_value(which), value, "{which:?}: 終えた後");
        assert_eq!(fixture.history(), history, "{which:?}");
    }
}

#[test]
fn k15_arrows_do_nothing_while_the_app_is_closing() {
    for which in [Which::Volume, Which::Rate] {
        let mut fixture = scene("f212-keys-k15-closing", which);
        fixture.save_as("closing");
        fixture.click_knob(which);
        let value = fixture.slider_value(which);
        fixture.push_close();
        fixture.send_events(vec![key_event(NONE, RIGHT)]);
        assert!(fixture.app().shutting_down_for_test(), "{which:?}: 前提");
        assert_eq!(fixture.slider_value(which), value, "{which:?}");
    }
}

#[test]
fn k15_arrows_do_nothing_while_typing_in_a_field() {
    for which in [Which::Volume, Which::Pan, Which::Rate, Which::Modulation] {
        let mut fixture = scene("f212-keys-k15-text", which);
        fixture.click_knob(which);
        let value = fixture.slider_value(which);
        let history = fixture.history();
        fixture.focus_field("名前");
        fixture.send_key(NONE, RIGHT);
        fixture.send_key(NONE, LEFT);
        fixture.send_key(NONE, LEFT);
        assert_eq!(fixture.slider_value(which), value, "{which:?}");
        fixture.press_enter();
        assert_eq!(fixture.slider_value(which), value, "{which:?}: 確定の後");
        assert_eq!(fixture.history(), history, "{which:?}");
    }
}

// ---- Tab と押しが同じ描画 ----

#[test]
fn a_press_after_tab_in_the_same_frame_frames_the_pressed_slider() {
    for which in [Which::Volume, Which::Rate] {
        for mods in [NONE, Modifiers::SHIFT] {
            let mut fixture = scene("f212-keys-tab-press", which);
            let other = if which == Which::Volume {
                Which::Pan
            } else {
                Which::Timing
            };
            fixture.click_knob(other);
            let pos = fixture.knob_pos(which);
            fixture.frame_with(vec![
                key_event(mods, Key::Tab),
                Event::PointerMoved(pos),
                button_event(pos, PointerButton::Primary, true),
            ]);
            let what = format!("{which:?} {mods:?}");
            fixture.assert_frame_on(which, &what);
            fixture.release_frame(pos);
            fixture.harness.run();
            fixture.assert_frame_on(which, &format!("{what}: 離した後"));
        }
    }
}

#[test]
fn a_tab_after_a_press_in_the_same_frame_still_moves_the_focus() {
    for earlier_tab in [false, true] {
        let mut fixture = scene("f212-keys-press-tab", Which::Volume);
        let pos = fixture.knob_pos(Which::Volume);
        let mut events = vec![
            Event::PointerMoved(pos),
            button_event(pos, PointerButton::Primary, true),
            key_event(NONE, Key::Tab),
            button_event(pos, PointerButton::Primary, false),
        ];
        if earlier_tab {
            events.insert(0, key_event(NONE, Key::Tab));
        }
        fixture.send_events(events);
        fixture.assert_no_frame(&format!("Tab で次の欄へ (先にも Tab: {earlier_tab})"));
    }
}

// ---- 離す出来事がないまま、フォーカスを失ったボタン ----

/// `which` のスライダーに枠を付けて、中ほどの値にした場面で、`button` を押したまま、フォーカスを失って戻る。
/// `one_frame` なら、戻るのと → を同じ描画にする。 → を押した後の値を返す。
fn arrow_after_focus_loss(which: Which, button: PointerButton, one_frame: bool) -> f64 {
    let mut fixture = scene("f212-keys-focus-loss", which);
    let (start, _, _) = middle_steps(which);
    fixture.set_slider(which, start);
    if button == PointerButton::Primary {
        // 枠を付ける押しを、離さないままにする
        let pos = fixture.knob_pos(which);
        fixture.press_frame(pos);
    } else {
        let blank = fixture.blank_pos();
        fixture.send_events(vec![
            Event::PointerMoved(blank),
            button_event(blank, button, true),
        ]);
    }
    let lost = [Event::WindowFocused(false), Event::WindowFocused(true)];
    if !one_frame {
        fixture.send_events(lost.to_vec());
    }
    if button != PointerButton::Primary {
        // 右ボタンは離れないまま、左のクリックで枠を付ける
        let pos = fixture.knob_pos(which);
        if one_frame {
            fixture.focus_without_drawing(which);
        } else {
            fixture.press_frame(pos);
            fixture.release_frame(pos);
        }
    }
    let mut events = if one_frame { lost.to_vec() } else { Vec::new() };
    events.push(key_event(NONE, RIGHT));
    fixture.send_events(events);
    fixture.slider_value(which)
}

#[test]
fn k15_arrows_work_again_after_losing_focus_with_a_button_down() {
    for (which, expected) in [(Which::Volume, -2.5), (Which::Pan, 0.05)] {
        for button in [PointerButton::Primary, PointerButton::Secondary] {
            for one_frame in [false, true] {
                assert_eq!(
                    arrow_after_focus_loss(which, button, one_frame),
                    expected,
                    "{which:?} {button:?} 1 回の描画: {one_frame}"
                );
            }
        }
    }
}

#[test]
fn k15_percent_arrows_work_again_after_losing_focus_with_a_button_down() {
    for which in [Which::Rate, Which::Timing] {
        for button in [PointerButton::Primary, PointerButton::Secondary] {
            for one_frame in [false, true] {
                assert_eq!(
                    arrow_after_focus_loss(which, button, one_frame),
                    51.0,
                    "{which:?} {button:?} 1 回の描画: {one_frame}"
                );
            }
        }
    }
}

#[test]
fn k15_an_arrow_before_the_focus_loss_in_the_same_frame_is_still_dropped() {
    let mut fixture = scene("f212-keys-before-loss", Which::Volume);
    fixture.set_slider(Which::Volume, -3.0);
    let blank = fixture.blank_pos();
    fixture.send_events(vec![
        Event::PointerMoved(blank),
        button_event(blank, PointerButton::Secondary, true),
    ]);
    fixture.focus_without_drawing(Which::Volume);
    fixture.send_events(vec![key_event(NONE, RIGHT), Event::WindowFocused(false)]);
    assert_eq!(fixture.track_at(0).volume_db, -3.0);
}

// ---- 離した後に当てる ← / → の対象 ----

/// 補正率の左端を押した (値は 0) 場面。 返す位置は、押している位置。
fn pressed_rate_at_its_left_end(label: &str) -> (Fixture, Pos2) {
    let mut fixture = scene(label, Which::Rate);
    fixture.set_slider(Which::Timing, 50.0);
    let pos = end_pos(&fixture, Which::Rate, false);
    fixture.press_frame(pos);
    assert_eq!(fixture.slider_value(Which::Rate), 0.0, "前提");
    (fixture, pos)
}

#[test]
fn a_deferred_arrow_goes_to_the_slider_that_had_the_frame() {
    let mut fixture = scene("f212-keys-deferred-other", Which::Rate);
    fixture.set_slider(Which::Timing, 50.0);
    // 同じ描画の後の押しの位置が、離した方の `egui::Slider` の値にもなるので、2 本の右端 (同じ x) を押す
    let rate = end_pos(&fixture, Which::Rate, true);
    let timing = end_pos(&fixture, Which::Timing, true);
    assert_eq!(rate.x, timing.x, "前提: 右端がそろっている");
    fixture.press_frame(rate);
    fixture.send_events(vec![
        button_event(rate, PointerButton::Primary, false),
        key_event(NONE, LEFT),
        Event::PointerMoved(timing),
        button_event(timing, PointerButton::Primary, true),
    ]);
    fixture.send_events(vec![button_event(timing, PointerButton::Primary, false)]);
    assert_eq!(fixture.slider_value(Which::Rate), 99.0);
    assert_eq!(fixture.slider_value(Which::Timing), 100.0);
}

#[test]
fn a_deferred_arrow_survives_a_later_press_outside() {
    let (mut fixture, pos) = pressed_rate_at_its_left_end("f212-keys-deferred-outside");
    // 同じ描画の後の押しの位置が `egui::Slider` の値になるので、同じ x の、下のステータス表示を押す
    let outside = pos2(pos.x, fixture.blank_pos().y);
    fixture.send_events(vec![
        button_event(pos, PointerButton::Primary, false),
        key_event(NONE, RIGHT),
        Event::PointerMoved(outside),
        button_event(outside, PointerButton::Primary, true),
    ]);
    fixture.send_events(vec![button_event(outside, PointerButton::Primary, false)]);
    assert_eq!(fixture.slider_value(Which::Rate), 1.0);
    fixture.assert_no_frame("外を押した");
}

#[test]
fn a_deferred_arrow_is_dropped_when_its_slider_is_not_shown() {
    let (mut fixture, pos) = pressed_rate_at_its_left_end("f212-keys-deferred-hidden");
    // 「ガイド」への切り替えを、同じ描画に入れる
    fixture
        .harness
        .get_by_role_and_label(Role::Button, "ガイド")
        .click_accesskit();
    fixture.send_events(vec![
        button_event(pos, PointerButton::Primary, false),
        key_event(NONE, RIGHT),
    ]);
    fixture.press_button_without_pointer("詳細");
    assert_eq!(fixture.slider_value(Which::Rate), 0.0);
}

// ---- K7: 右ペインと関係のない画面の変化では、枠が残る ----

/// 右ペインの 7 本 (トラック一覧の音量を除く)。
const SIDE_PANE: [Which; 7] = [
    Which::Volume,
    Which::Pan,
    Which::Modulation,
    Which::Drift,
    Which::Rate,
    Which::Timing,
    Which::GuideModulation,
];

impl Fixture {
    /// 枠が `which` に残り、→ で値が 1 つ増え、選んだ音符は動かない。 値は `up` になる。
    #[track_caller]
    fn assert_framed_slider_steps(&mut self, which: Which, up: f64, what: &str) {
        self.assert_frame_on(which, what);
        self.send_key(NONE, RIGHT);
        assert_eq!(self.slider_value(which), up, "{which:?} {what}: →");
        assert_eq!(timing_of(self, 1), None, "{which:?} {what}: 音符は動かない");
    }
}

#[test]
fn k7_scrolling_the_track_list_keeps_the_side_pane_frames() {
    for which in SIDE_PANE {
        let mut fixture = scene("f212-keys-k7-list", which);
        // 一覧の行がはみ出す数にする
        let path = fixture.tmp.write("other.wav", &silent_wav(1, &[]));
        for _ in 0..11 {
            fixture.load(&path);
        }
        fixture.click_row(0);
        fixture.select_notes_of(0, &[1]);
        fixture.click_knob(which);
        let (start, ..) = middle_steps(which);
        fixture.set_slider(which, start);
        let list = must(fixture.app().layout().track_list, "track_list");
        fixture.hover(list.center());
        // ホイール 1 段ずつ、末尾の近くまで回す。 途中で、見えている行の数が変わる
        let rows = fixture.app().layout().track_volume_sliders.len();
        let mut rows_changed = false;
        for turn in 1..=14 {
            let before = fixture.app().vertical_scroll();
            fixture.lines(1.0, NONE);
            assert!(fixture.app().vertical_scroll() > before, "前提: 動く");
            rows_changed |= fixture.app().layout().track_volume_sliders.len() != rows;
            fixture.assert_frame_on(which, &format!("{turn} 回目のホイール"));
        }
        assert!(rows_changed, "前提: {which:?} 見えている行の数が変わる");
        let (_, up, _) = middle_steps(which);
        fixture.assert_framed_slider_steps(which, up, "ホイールの後");
    }
}

#[test]
fn k7_a_track_added_while_framed_keeps_the_side_pane_frames() {
    for which in SIDE_PANE {
        let mut fixture = scene("f212-keys-k7-added", which);
        fixture.click_knob(which);
        let (start, up, _) = middle_steps(which);
        fixture.set_slider(which, start);
        // 押さずに読み込みを始めて、終わるのを待つ
        let path = fixture.tmp.write("other.wav", &silent_wav(1, &[]));
        fixture
            .session_mut()
            .start_load(TrackRole::CoverVocal, path);
        fixture.wait_jobs();
        fixture.harness.run_steps(3);
        assert_eq!(fixture.track_count(), 2, "前提: トラックが増える");
        assert_eq!(
            fixture.selected_note_ids().len(),
            1,
            "前提: 音符は選んだまま"
        );
        fixture.assert_framed_slider_steps(which, up, "トラックが増えた後");
    }
}
