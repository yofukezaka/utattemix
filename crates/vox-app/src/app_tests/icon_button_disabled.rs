//! 押せないアイコンのボタンの見た目の画面のテスト (feature doc f253)。
//!
//! 色の期待値は実装計画の表の literal。 薄い色は、押せるときの色を不透明度 0.5 にした色である。 終了の待ちは、
//! `vocal_separation` の偽物で、自動保存の書き込みを止めて作る。 文字の形や幅は見ない。

use std::ops::Deref;

use egui::accesskit::{Role, Toggled};
use egui::epaint::ColorMode;
use egui::{Key, Rect, Shape};
use vox_core::test_doubles::autosave_fs::ScriptAutosaveFs;
use vox_core::{AutosaveFs, CompareTarget, SongKey};

use super::vocal_separation::{Scene, Setup};
use super::*;
use crate::availability::Availability;
use crate::test_shapes::{corners_at, keep_long_presses, near, painted_shapes};
use crate::theme;
use crate::toolbar::{self, ToolbarCommand, ToolbarState};

/// 9 つのアイコンのボタンの名前 (`再生` は停止中の名前)。
const NAMES: [&str; 9] = [
    "元に戻す",
    "やり直す",
    "先頭へ",
    "停止",
    "再生",
    "ループ再生",
    "縮小",
    "全体を表示",
    "拡大",
];

// ---- 色 ----

/// ボタンの背景の塗り (描いた順) と、記号の色 (重複なし)。
#[derive(Debug, PartialEq)]
pub(super) struct Look {
    fills: Vec<Color32>,
    marks: Vec<Color32>,
}

fn one(fill: Color32, mark: Color32) -> Look {
    Look {
        fills: vec![fill],
        marks: vec![mark],
    }
}

/// 押せる、通常の色。
pub(super) fn normal() -> Look {
    one(
        Color32::from_rgb(0x2A, 0x2F, 0x3A),
        Color32::from_rgb(0xE6, 0xE8, 0xEE),
    )
}

/// 薄い、通常の色。
pub(super) fn faded() -> Look {
    one(
        Color32::from_rgba_premultiplied(21, 24, 29, 128),
        Color32::from_rgba_premultiplied(115, 116, 119, 128),
    )
}

/// 押せる、オンの色。
fn on() -> Look {
    one(
        Color32::from_rgb(0x5A, 0x3B, 0x1F),
        Color32::from_rgb(0xFF, 0x9F, 0x45),
    )
}

/// 薄い、オンの色。
fn on_faded() -> Look {
    one(
        Color32::from_rgba_premultiplied(45, 30, 16, 128),
        Color32::from_rgba_premultiplied(128, 80, 35, 128),
    )
}

/// 押せる、`再生`・`一時停止` の色 (灰色の丸の上に橙の丸)。
fn play() -> Look {
    Look {
        fills: vec![
            Color32::from_rgb(0x2A, 0x2F, 0x3A),
            Color32::from_rgb(0xFF, 0x9F, 0x45),
        ],
        marks: vec![Color32::from_rgb(0x14, 0x16, 0x1B)],
    }
}

/// 薄い、`再生`・`一時停止` の色。
fn play_faded() -> Look {
    Look {
        fills: vec![
            Color32::from_rgba_premultiplied(21, 24, 29, 128),
            Color32::from_rgba_premultiplied(128, 80, 35, 128),
        ],
        marks: vec![Color32::from_rgba_premultiplied(10, 11, 14, 128)],
    }
}

/// 押している間の色。
pub(super) fn pressed() -> Look {
    one(
        Color32::from_rgb(0x3A, 0x40, 0x50),
        Color32::from_rgb(0xE6, 0xE8, 0xEE),
    )
}

/// `再生`・`一時停止` の、押している間の色。
fn play_pressed() -> Look {
    Look {
        fills: vec![
            Color32::from_rgb(0x3A, 0x40, 0x50),
            Color32::from_rgb(0xE0, 0x86, 0x30),
        ],
        marks: vec![Color32::from_rgb(0x14, 0x16, 0x1B)],
    }
}

/// `rect` のボタンに描いた色。 記号は、背景の四角を除く、ボタンの領域の中の透明でない図形の色。
pub(super) fn look_at(shapes: &[Shape], rect: Rect) -> Look {
    let fills = corners_at(shapes, rect)
        .into_iter()
        .map(|(fill, _)| fill)
        .filter(|fill| fill.a() > 0)
        .collect();
    let inside = |bounds: Rect| rect.expand(1.0).contains_rect(bounds);
    let mut marks = Vec::new();
    for shape in shapes {
        let colors = match shape {
            Shape::Path(path) if inside(Rect::from_points(&path.points)) => {
                let line = match path.stroke.color {
                    ColorMode::Solid(color) => color,
                    ColorMode::UV(_) => Color32::TRANSPARENT,
                };
                vec![path.fill, line]
            }
            Shape::LineSegment { points, stroke } if inside(Rect::from_points(points)) => {
                vec![stroke.color]
            }
            Shape::Rect(shape) if !near(shape.rect, rect) && inside(shape.rect) => {
                vec![shape.fill]
            }
            // 文字の色は、不透明度を掛けた後の mesh の頂点の色
            Shape::Text(text) if rect.contains(text.visual_bounding_rect().center()) => {
                vec![text.galley.rows[0].row.visuals.mesh.vertices[0].color]
            }
            _ => continue,
        };
        for color in colors {
            if color.a() > 0 && !marks.contains(&color) {
                marks.push(color);
            }
        }
    }
    Look { fills, marks }
}

fn look_of(fixture: &Fixture, name: &str) -> Look {
    look_at(&fixture.shapes(), fixture.button_rect(name))
}

/// ポインターを外して描き直す (重ねている色を読まないように)。
fn without_pointer(fixture: &mut Fixture) {
    fixture.harness.remove_cursor();
    fixture.harness.run_steps(3);
}

fn is_disabled(fixture: &Fixture, name: &str) -> bool {
    fixture
        .part(Role::Button, name)
        .accesskit_node()
        .is_disabled()
}

/// ボタン `name` の中心で押したままにする。
fn hold(fixture: &mut Fixture, name: &str) {
    keep_long_presses(&fixture.harness.ctx);
    let center = fixture.button_rect(name).center();
    fixture.harness.hover_at(center);
    fixture.harness.drag_at(center);
    fixture.harness.run_steps(3);
}

// ---- 終了の待ちの場面 ----

/// 終了の待ちに入れる場面。
struct Closing {
    scene: Scene,
    fs: Arc<ScriptAutosaveFs>,
}

impl Closing {
    /// カラオケ音源を 1 つ読み込んだ画面 (`元に戻す` だけが押せる)。
    fn new(label: &str) -> Closing {
        let fs = ScriptAutosaveFs::new();
        let mut scene = Setup::new()
            .manual_only()
            .autosave(Arc::clone(&fs) as Arc<dyn AutosaveFs>)
            .launch(label);
        scene.load_as("カラオケ音源", "a");
        without_pointer(&mut scene);
        Closing { scene, fs }
    }

    /// 読み込みを元に戻した画面 (`やり直す` だけが押せる)。
    fn redo_only(label: &str) -> Closing {
        let mut closing = Closing::new(label);
        // 元に戻すと版が起点に戻る。 起点のままだと終了の待ちを作る自動保存が書き込まれないので、先に 1 回書き込む
        closing.scene.autosave_once();
        closing.scene.undo();
        closing
    }
}

impl Deref for Closing {
    type Target = Fixture;

    fn deref(&self) -> &Fixture {
        &self.scene
    }
}

/// 履歴の 2 場面の、(名前, 場面, `元に戻す` が押せるか)。 `やり直す` はその逆。
fn histories(label: &str) -> [(&'static str, Closing, bool); 2] {
    [
        ("元に戻すだけ", Closing::new(&format!("{label}-undo")), true),
        (
            "やり直すだけ",
            Closing::redo_only(&format!("{label}-redo")),
            false,
        ),
    ]
}

/// 終了の待ちに入る前の、`name` の色。
fn before_closing(name: &str, undo: bool) -> Look {
    match name {
        "元に戻す" if !undo => faded(),
        "やり直す" if undo => faded(),
        "再生" => play(),
        _ => normal(),
    }
}

/// 終了の待ちの間の、`name` の色 (`ループ再生` はオフ)。
fn while_closing(name: &str) -> Look {
    if name == "再生" {
        play_faded()
    } else {
        faded()
    }
}

// ---- T1: 元に戻す・やり直す ----

#[test]
fn t1_undo_and_redo_keep_their_colors_without_history() {
    let mut fixture = Fixture::new("ib-t1a");
    without_pointer(&mut fixture);
    assert_eq!(look_of(&fixture, "元に戻す"), faded(), "0 件: 元に戻す");
    assert_eq!(look_of(&fixture, "やり直す"), faded(), "0 件: やり直す");

    fixture.load_wav("sine.wav", 44100, 100);
    without_pointer(&mut fixture);
    assert_eq!(look_of(&fixture, "元に戻す"), normal(), "1 件: 元に戻す");
    assert_eq!(look_of(&fixture, "やり直す"), faded(), "1 件: やり直す");

    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run_steps(3);
    assert_eq!(look_of(&fixture, "元に戻す"), faded(), "戻した: 元に戻す");
    assert_eq!(look_of(&fixture, "やり直す"), normal(), "戻した: やり直す");
}

#[test]
fn t1_a_drag_does_not_change_the_colors_of_undo_and_redo() {
    // 押せる条件は履歴の有無だけで、ドラッグの途中は理由を出さないだけである。 ドラッグの前、途中、後のどれでも、
    // 履歴のある側は通常の色で、ない側は 1 回だけ薄い
    let mut fixture = Fixture::new("ib-t1b");
    fixture.load_wav("sine.wav", 44100, 100);
    without_pointer(&mut fixture);
    for (what, undo, redo) in [
        ("元に戻すだけ", normal(), faded()),
        ("やり直すだけ", faded(), normal()),
    ] {
        let assert_colors = |fixture: &Fixture, when: &str| {
            assert_eq!(
                look_of(fixture, "元に戻す"),
                undo,
                "{what}、{when}: 元に戻す"
            );
            assert_eq!(
                look_of(fixture, "やり直す"),
                redo,
                "{what}、{when}: やり直す"
            );
        };
        assert_colors(&fixture, "ドラッグの前");

        assert!(fixture.session_mut().begin_transaction());
        fixture.harness.run_steps(3);
        assert!(fixture.session().in_transaction(), "{what}: ドラッグの途中");
        assert_colors(&fixture, "ドラッグの途中");

        fixture.session_mut().commit_transaction();
        fixture.harness.run_steps(3);
        assert!(!fixture.session().in_transaction(), "{what}: ドラッグの後");
        assert_colors(&fixture, "ドラッグの後");

        fixture.harness.key_press_modifiers(CTRL, Key::Z);
        fixture.harness.run_steps(3);
    }
}

// ---- T2: 終了の待ちの間の 9 つのボタン ----

#[test]
fn t2_all_nine_buttons_are_faded_once_while_closing() {
    for (what, mut closing, undo) in histories("ib-t2") {
        for name in NAMES {
            assert_eq!(
                look_of(&closing, name),
                before_closing(name, undo),
                "{what}、前: {name}"
            );
        }

        let stop = closing.scene.stop_the_shutdown(&closing.fs);
        without_pointer(&mut closing.scene);
        for name in NAMES {
            assert_eq!(
                look_of(&closing, name),
                while_closing(name),
                "{what}、待ちの間: {name}"
            );
        }
        stop.release();
    }
}

// ---- T3: 終了の待ちの間のループ再生 ----

#[test]
fn t3_the_loop_button_keeps_its_on_colors_while_closing() {
    for looping in [false, true] {
        let mut closing = Closing::new(&format!("ib-t3-{looping}"));
        if looping {
            closing.scene.click_button("ループ再生");
            without_pointer(&mut closing.scene);
        }
        let (before, after) = if looping {
            (on(), on_faded())
        } else {
            (normal(), faded())
        };
        assert_eq!(look_of(&closing, "ループ再生"), before, "前: {looping}");

        let stop = closing.scene.stop_the_shutdown(&closing.fs);
        without_pointer(&mut closing.scene);
        let toggled = if looping {
            Toggled::True
        } else {
            Toggled::False
        };
        assert_eq!(
            closing
                .part(Role::Button, "ループ再生")
                .accesskit_node()
                .toggled(),
            Some(toggled),
            "{looping}"
        );
        assert_eq!(
            look_of(&closing, "ループ再生"),
            after,
            "待ちの間: {looping}"
        );
        stop.release();
    }
}

// ---- T4: 押したまま、重ねたまま ----

#[test]
fn t4_a_button_held_while_closing_starts_has_the_normal_colors() {
    let cases = NAMES
        .iter()
        .map(|&name| (name, false))
        .chain([("ループ再生", true)]);
    for (index, (name, looping)) in cases.enumerate() {
        let what = format!("{name} (ループ {looping})");
        // `やり直す` は、押せる履歴で押す
        let label = format!("ib-t4a-{index}");
        let mut closing = if name == "やり直す" {
            Closing::redo_only(&label)
        } else {
            Closing::new(&label)
        };
        if looping {
            closing.scene.click_button("ループ再生");
        }
        // 保存のクリックは押下を離すので、保存してから押す
        closing.scene.save_as("p");
        without_pointer(&mut closing.scene);
        hold(&mut closing.scene, name);
        let (held, after) = match name {
            "再生" => (play_pressed(), play_faded()),
            _ if looping => (on(), on_faded()),
            _ => (pressed(), faded()),
        };
        assert_eq!(look_of(&closing, name), held, "押している: {what}");

        let stop = closing.scene.stop_the_saved_shutdown(&closing.fs);
        assert!(
            closing
                .harness
                .ctx
                .input(|input| input.pointer.primary_down()),
            "押したまま: {what}"
        );
        assert_eq!(look_of(&closing, name), after, "待ちの間: {what}");
        stop.release();
    }
}

/// `toolbar::show` だけの画面の状態。
struct Bar {
    playing: bool,
    disabled: bool,
    commands: Vec<ToolbarCommand>,
}

fn bar_screen(playing: bool) -> Harness<'static, Bar> {
    let state = Bar {
        playing,
        disabled: false,
        commands: Vec::new(),
    };
    let mut harness = with_app_fonts(Harness::builder())
        .with_size(vec2(1400.0, 60.0))
        .build_ui_state(
            |ui, bar: &mut Bar| {
                if bar.disabled {
                    ui.disable();
                }
                let toolbar = ToolbarState {
                    undo: Availability::ENABLED,
                    redo: Availability::ENABLED,
                    playing: bar.playing,
                    looping: false,
                    position: "0:00.000".to_string(),
                    bar_beat: "—".to_string(),
                    bpm: "— BPM".to_string(),
                    time_signature: "4/4",
                    tempo_window_open: false,
                    key: SongKey::default(),
                    compare_target: CompareTarget::None,
                    split_compare: false,
                };
                bar.commands.extend(toolbar::show(ui, &toolbar).command);
            },
            state,
        );
    theme::apply(&harness.ctx);
    keep_long_presses(&harness.ctx);
    harness.run();
    harness
}

#[test]
fn t4_the_pause_button_keeps_the_normal_orange_while_disabled() {
    for (name, playing) in [("再生", false), ("一時停止", true)] {
        let mut harness = bar_screen(playing);
        let rect = harness.get_by_role_and_label(Role::Button, name).rect();
        let look = |harness: &Harness<'_, Bar>| look_at(&painted_shapes(harness), rect);
        harness.hover_at(rect.center());
        harness.drag_at(rect.center());
        harness.run();
        assert_eq!(look(&harness), play_pressed(), "押している: {name}");

        harness.state_mut().disabled = true;
        harness.run();
        assert_eq!(look(&harness), play_faded(), "無効: {name}");

        harness.drop_at(rect.center());
        harness.run();
        assert_eq!(
            harness.state().commands,
            [],
            "離してもクリックしない: {name}"
        );
    }
}

#[test]
fn t4_the_pointer_over_a_button_does_not_change_it_while_closing() {
    for (what, mut closing, _) in histories("ib-t4p") {
        let stop = closing.scene.stop_the_shutdown(&closing.fs);
        keep_long_presses(&closing.harness.ctx);
        for name in NAMES {
            without_pointer(&mut closing.scene);
            let center = closing.button_rect(name).center();
            closing.scene.harness.hover_at(center);
            closing.scene.harness.run_steps(3);
            assert_eq!(
                look_of(&closing, name),
                while_closing(name),
                "{what}、重ねる: {name}"
            );
            closing.scene.harness.drag_at(center);
            closing.scene.harness.run_steps(3);
            assert_eq!(
                look_of(&closing, name),
                while_closing(name),
                "{what}、押す: {name}"
            );
            closing.scene.harness.drop_at(center);
            closing.scene.harness.run_steps(3);
        }
        stop.release();
    }
}

// ---- T5: 吹き出しと読み上げ ----

#[test]
fn t5_hints_and_names_while_closing_are_unchanged() {
    const NO_UNDO: &[&str] = &["元に戻す (Ctrl+Z)", "元に戻せる操作がありません"];
    const NO_REDO: &[&str] = &["やり直す (Ctrl+Y)", "やり直せる操作がありません"];
    const NONE: &[&str] = &[];
    for (what, mut closing, undo) in histories("ib-t5") {
        let stop = closing.scene.stop_the_shutdown(&closing.fs);
        for name in NAMES {
            // 履歴のない側だけが、ボタン自体も無効で、理由を出す
            let lines = match name {
                "元に戻す" if !undo => NO_UNDO,
                "やり直す" if undo => NO_REDO,
                _ => NONE,
            };
            assert_eq!(
                closing.scene.tooltip_of(Role::Button, name),
                lines,
                "{what}、吹き出し: {name}"
            );
            // 読み上げは、9 つとも名前のまま無効 (親が無効)
            assert!(is_disabled(&closing, name), "{what}、無効: {name}");
        }
        stop.release();
    }
}
