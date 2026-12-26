//! 別ウィンドウと確認のダイアログの枠、余白、題 (feature doc f189 の R8)。
//!
//! 期待値は design doc の `### 確認のダイアログと別ウィンドウ`、`### 大きさと余白`、`### 文字の大きさ` の literal。
//! 枠は、背景 `#1C1F26`、1 px の `#2A2F3A` の線、角 24。 中身は、線の内側の 24 px の余白の中にある。

use egui::accesskit::Role;
use egui::epaint::{RectShape, TextShape};
use egui::{CornerRadius, Rect, Stroke};

use super::fonts_layout::{SCALES, loaded_fixture, report_missing_app_fonts};
use super::*;
use crate::confirm_dialog::{self, ManualOverwriteCounts, ManualOverwriteTarget};
use crate::test_shapes::{near, painted_shapes};
use crate::{recovery_dialog, theme};

const PANEL: Color32 = Color32::from_rgb(0x1C, 0x1F, 0x26);
const BORDER: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const PRESSED: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);

// ---- 共通 ----

/// 確認のダイアログと別ウィンドウの枠の見た目の四角。
fn frames(shapes: &[Shape]) -> Vec<Rect> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape)
                if shape.fill == PANEL
                    && shape.stroke == Stroke::new(1.0, BORDER)
                    && shape.corner_radius == CornerRadius::same(24) =>
            {
                Some(shape.rect)
            }
            _ => None,
        })
        .collect()
}

/// `frame` の下に、10 px ずれて 24 px ぼけた、不透明度 100/255 の黒い影があること。
#[track_caller]
fn assert_shadow(shapes: &[Shape], frame: Rect, what: &str) {
    let below = frame.translate(vec2(0.0, 10.0));
    let shadows: Vec<(f32, Color32, CornerRadius)> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if shape.blur_width > 0.0 && near(shape.rect, below) => {
                Some((shape.blur_width, shape.fill, shape.corner_radius))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        shadows,
        [(24.0, Color32::from_black_alpha(100), CornerRadius::same(24))],
        "{what}: 影"
    );
}

/// 名前と役割と矩形。
#[derive(Debug, Clone)]
struct Part {
    role: Role,
    name: String,
    rect: Rect,
}

/// `nodes` のうちの文と部品。 ウィンドウの閉じるボタンは含めない。
fn parts_of<'tree>(nodes: impl Iterator<Item = egui_kittest::Node<'tree>>) -> Vec<Part> {
    nodes
        .filter_map(|node| {
            let access = node.accesskit_node();
            let role = access.role();
            let wanted = matches!(
                role,
                Role::Label
                    | Role::Button
                    | Role::ComboBox
                    | Role::CheckBox
                    | Role::RadioButton
                    | Role::TextInput
            );
            if !wanted || access.bounding_box().is_none() {
                return None;
            }
            // 文の役割のノードは、文を `value` に持つ
            let name = access
                .label()
                .or_else(|| access.value())
                .unwrap_or_default();
            let rect = node.rect();
            (name != "Close window").then_some(Part { role, name, rect })
        })
        .collect()
}

/// `inside` の中にある、文と部品。
fn parts_in<State>(harness: &Harness<'_, State>, inside: Rect) -> Vec<Part> {
    let mut parts = parts_of(harness.root().children_recursive());
    parts.retain(|part| inside.contains(part.rect.center()));
    parts
}

/// 題 `title` を持つ別ウィンドウの中の、文と部品。
fn window_parts<State>(harness: &Harness<'_, State>, title: &str) -> Vec<Part> {
    let window = harness.get_by_role_and_label(Role::Window, title);
    parts_of(window.children_recursive())
}

fn union(parts: &[Part]) -> Rect {
    parts
        .iter()
        .fold(Rect::NOTHING, |all, part| all.union(part.rect))
}

#[track_caller]
fn assert_px(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 1.0 / 32.0,
        "{what}: {actual} は {expected} のはず"
    );
}

// ---- 別ウィンドウ ----

/// 別ウィンドウの題と、開き方。
type Opener = (&'static str, fn(&mut Fixture));

const TEMPO: Opener = ("テンポと拍子", |fixture| {
    fixture.open_tempo_window("— BPM");
});
const EXPORT: Opener = ("MIX 音源を書き出す", |fixture| fixture.open_export());
const AUDIO: Opener = ("オーディオ設定", |fixture| {
    fixture.click_label("設定");
    fixture.press("オーディオ設定…");
    fixture.settle();
});
const CACHE: Opener = ("キャッシュ設定", |fixture| {
    fixture.click_label("設定");
    fixture.press("キャッシュ設定…");
    fixture.wait_jobs();
});
const LICENSE: Opener = ("ライセンス表記", |fixture| {
    fixture.click_menu("ヘルプ");
    fixture.press("ライセンス表記");
});
const ERROR: Opener = ("エラー", |fixture| {
    let path = fixture.tmp.write("broken.wav", b"broken");
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs();
});

/// 「エラー」の幅は中身の文で決まるので、右の余白を確かめるときは、どの書体でも最小の幅を超える長い名前を読み込む。
const LONG_ERROR: Opener = ("エラー", |fixture| {
    let name = format!("{}.wav", "a".repeat(100));
    let path = fixture.tmp.write(&name, b"broken");
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.wait_jobs();
});

const WINDOWS: [Opener; 6] = [TEMPO, EXPORT, AUDIO, CACHE, LICENSE, ERROR];

/// 題の文字が `title` で、`frame` の中にあるもの。
#[track_caller]
fn title_text(shapes: &[Shape], frame: Rect, title: &str) -> TextShape {
    let found: Vec<&TextShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(text)
                if text.galley.text() == title
                    && frame.contains(text.pos + text.galley.size() / 2.0) =>
            {
                Some(text)
            }
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1, "枠の中の題「{title}」");
    found[0].clone()
}

fn text_rect(text: &TextShape) -> Rect {
    Rect::from_min_size(text.pos, text.galley.size())
}

/// 題 `title` を持つ別ウィンドウの枠。
#[track_caller]
fn window_frame<State>(harness: &Harness<'_, State>, title: &str) -> Rect {
    let area = harness.get_by_role_and_label(Role::Window, title).rect();
    let shapes = painted_shapes(harness);
    let found: Vec<Rect> = frames(&shapes)
        .into_iter()
        .filter(|frame| near(*frame, area))
        .collect();
    assert_eq!(found.len(), 1, "ウィンドウ「{title}」の枠 {area:?}");
    found[0]
}

/// 題の帯 (枠の上端から、中身の上端まで) に、枠のほかの塗りも線もないこと。
#[track_caller]
fn assert_no_title_band<State>(harness: &Harness<'_, State>, title: &str) {
    let frame = window_frame(harness, title);
    let shapes = painted_shapes(harness);
    let bottom = text_rect(&title_text(&shapes, frame, title)).bottom() + 16.0;
    let band = Rect::from_min_max(frame.min, Pos2::new(frame.right(), bottom));
    let painted: Vec<&RectShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape)
                if band.expand(1.0).contains_rect(shape.rect)
                    && !near(shape.rect, frame)
                    && (shape.fill.a() > 0 || shape.stroke.color.a() > 0) =>
            {
                Some(shape)
            }
            _ => None,
        })
        .collect();
    assert!(painted.is_empty(), "「{title}」の題の帯 {painted:?}");
}

#[test]
fn r8_the_six_windows_have_the_frame_and_the_shadow() {
    for (title, open) in WINDOWS {
        let mut fixture = loaded_fixture("rw-frame", 1.0);
        open(&mut fixture);
        let frame = window_frame(&fixture.harness, title);
        assert_shadow(&painted_shapes(&fixture.harness), frame, title);
    }
}

#[test]
fn r8_the_titles_are_16_px_in_the_middle_with_the_close_button_at_the_right() {
    for (title, open) in WINDOWS {
        let mut fixture = loaded_fixture("rw-title", 1.0);
        open(&mut fixture);
        let frame = window_frame(&fixture.harness, title);
        let text = title_text(&painted_shapes(&fixture.harness), frame, title);
        let size = text.galley.job.sections[0].format.font_id.size;
        assert_eq!(size, 16.0, "{title}: 題の大きさ");
        let text = text_rect(&text);
        // 線の 1 px と余白の 24 px。 文字は、行の中で物理ピクセルにそろえて置く
        assert!(
            (text.top() - frame.top() - 25.0).abs() <= 0.5,
            "{title}: 題の上 {text:?} {frame:?}"
        );

        let close: Vec<Rect> = fixture
            .harness
            .query_all_by_label("Close window")
            .map(|node| node.rect())
            .filter(|rect| frame.contains(rect.center()))
            .collect();
        let inner_left = frame.left() + 25.0;
        let inner_right = frame.right() - 25.0;
        if title == "エラー" {
            assert_eq!(close.len(), 0, "{title}: 閉じるボタンはない");
            assert!(
                (text.center().x - frame.center().x).abs() <= 1.0,
                "{title}: 題は中央 {text:?} {frame:?}"
            );
            continue;
        }
        assert_eq!(close.len(), 1, "{title}: 閉じるボタン");
        let close = close[0];
        assert_eq!(close.size(), vec2(16.0, 16.0), "{title}: 閉じる印の大きさ");
        // 閉じるボタンの場所は、題の行の高さの正方形で、中身の右端に置く
        let place = text_row_height(&fixture.harness.ctx, 16.0).max(16.0);
        assert!(
            (close.center().x - (inner_right - place / 2.0)).abs() <= 0.5,
            "{title}: 閉じるボタンは右端 {close:?} {frame:?}"
        );
        assert!(
            (close.center().y - text.center().y).abs() <= 1.0,
            "{title}: 閉じるボタンは題の行 {close:?} {text:?}"
        );
        // 題は、左の余白と閉じるボタンの間 (部品の間は 8 px) の中央
        let middle = (inner_left + inner_right - place - 8.0) / 2.0;
        assert!(
            (text.center().x - middle).abs() <= 1.0,
            "{title}: 題は中央 {text:?} {middle}"
        );
    }
}

#[test]
fn r8_the_contents_start_16_px_below_the_title_inside_24_px_margins() {
    report_missing_app_fonts("r8_the_contents_start_16_px_below_the_title_inside_24_px_margins");
    // (開き方, 題の下端から、いちばん上の文か部品の上端まで, 中身の幅が決まっているウィンドウの幅)。 「テンポと拍子」は、
    // いちばん上が区切りの名前の空の行 (20 px) と部品の間 4 px なので、16 + 24。 「書き出し」は、中身の幅が 480 px
    // と決まっていて、文の右端が中身の右端まで届くかは書体で変わるので、ウィンドウの幅 (線 1 px、余白 24 px、中身 480
    // px、余白 24 px、線 1 px) で右の余白を確かめる
    for ((title, open), top, fixed_width) in [
        (TEMPO, 40.0, None),
        (EXPORT, 16.0, Some(530.0)),
        (AUDIO, 16.0, None),
        (LICENSE, 16.0, None),
        (LONG_ERROR, 16.0, None),
    ] {
        let mut fixture = loaded_fixture("rw-margin", 1.0);
        open(&mut fixture);
        let frame = window_frame(&fixture.harness, title);
        let shapes = painted_shapes(&fixture.harness);
        let title_bottom = text_rect(&title_text(&shapes, frame, title)).bottom();
        let content = union(&window_parts(&fixture.harness, title));
        assert_px(content.left() - frame.left(), 25.0, &format!("{title}: 左"));
        assert!(
            (content.top() - title_bottom - top).abs() <= 0.5,
            "{title}: 題と中身の間 {content:?} {title_bottom}"
        );
        if title == LICENSE.0 {
            // 本文はスクロールするので、下の文は枠の外まで続く。 本文の高さ 480 px の下に、余白と線がある
            assert!(
                (frame.bottom() - (content.top() + 480.0) - 25.0).abs() <= 0.5,
                "{title}: 下 {content:?} {frame:?}"
            );
            assert_px(frame.width(), 690.0, &format!("{title}: 幅"));
        } else {
            assert_px(
                frame.bottom() - content.bottom(),
                25.0,
                &format!("{title}: 下"),
            );
            if let Some(width) = fixed_width {
                assert_px(frame.width(), width, &format!("{title}: 幅"));
                assert!(
                    content.right() <= frame.right() - 25.0 + 0.5,
                    "{title}: 右 {content:?} {frame:?}"
                );
            } else {
                assert!(
                    (frame.right() - content.right() - 25.0).abs() <= 1.0,
                    "{title}: 右 {content:?} {frame:?}"
                );
            }
        }
    }
}

/// 「キャッシュ設定」は、中身が狭く、右には egui の既定の幅の分の空きが残るので、左と上下を確かめる。 最初の行は
/// 高さ 20 px の行の中央に文を置くので、文の中心は、題の下端から 16 + 10。
#[test]
fn r8_the_contents_of_the_cache_window_start_below_the_title_inside_the_margins() {
    let mut fixture = loaded_fixture("rw-cache", 1.0);
    (CACHE.1)(&mut fixture);
    let frame = window_frame(&fixture.harness, CACHE.0);
    let shapes = painted_shapes(&fixture.harness);
    let title_bottom = text_rect(&title_text(&shapes, frame, CACHE.0)).bottom();
    let parts = window_parts(&fixture.harness, CACHE.0);
    let content = union(&parts);
    assert_px(content.left() - frame.left(), 25.0, "左");
    assert_px(frame.bottom() - content.bottom(), 25.0, "下");
    let first = parts.iter().find(|part| part.name == "使用量");
    let center = first.map_or(f32::NAN, |part| part.rect.center().y);
    assert!(
        (center - title_bottom - 26.0).abs() <= 0.5,
        "題と中身の間 {center} {title_bottom}"
    );
}

/// 共通の部品の高さは 32 px でも、文字だけの行 (「テンポと拍子」の最上段、「キャッシュ設定」の使用量) は高くならない。
#[test]
fn r3_the_text_only_rows_of_the_windows_keep_their_heights() {
    for pixels_per_point in SCALES {
        let mut fixture = loaded_fixture("rw-rows-tempo", pixels_per_point);
        (TEMPO.1)(&mut fixture);
        let frame = window_frame(&fixture.harness, TEMPO.0);
        let shapes = painted_shapes(&fixture.harness);
        let title_bottom = text_rect(&title_text(&shapes, frame, TEMPO.0)).bottom();
        let content = union(&window_parts(&fixture.harness, TEMPO.0));
        assert!(
            (content.top() - title_bottom - 40.0).abs() <= 0.5,
            "表示倍率 {pixels_per_point} の「テンポと拍子」: 題と中身の間 {content:?} {title_bottom}"
        );

        let mut fixture = loaded_fixture("rw-rows-cache", pixels_per_point);
        (CACHE.1)(&mut fixture);
        let frame = window_frame(&fixture.harness, CACHE.0);
        let shapes = painted_shapes(&fixture.harness);
        let title_bottom = text_rect(&title_text(&shapes, frame, CACHE.0)).bottom();
        let parts = window_parts(&fixture.harness, CACHE.0);
        let first = parts.iter().find(|part| part.name == "使用量");
        let center = first.map_or(f32::NAN, |part| part.rect.center().y);
        assert!(
            (center - title_bottom - 26.0).abs() <= 0.5,
            "表示倍率 {pixels_per_point} の「キャッシュ設定」: 題と中身の間 {center} {title_bottom}"
        );
    }
}

#[test]
fn r8_the_title_band_is_not_filled_in_front_or_behind() {
    for (title, open) in WINDOWS {
        let mut fixture = loaded_fixture("rw-band", 1.0);
        open(&mut fixture);
        assert_no_title_band(&fixture.harness, title);
    }
    // 後から開いた「キャッシュ設定」が前面で、「オーディオ設定」は後ろ
    let mut fixture = loaded_fixture("rw-behind", 1.0);
    (AUDIO.1)(&mut fixture);
    (CACHE.1)(&mut fixture);
    assert_no_title_band(&fixture.harness, AUDIO.0);
    assert_no_title_band(&fixture.harness, CACHE.0);
}

// ---- 別ウィンドウと、ドロップダウンの開いているときの色 ----

/// `inside` の中にある、最初のドロップダウンの矩形。
#[track_caller]
fn first_combo<State>(harness: &Harness<'_, State>, inside: Rect) -> Rect {
    let combo = parts_in(harness, inside)
        .into_iter()
        .filter(|part| part.role == Role::ComboBox)
        .min_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
    assert!(combo.is_some(), "{inside:?} の中の選択");
    combo.map_or(Rect::NOTHING, |part| part.rect)
}

/// `rect` のドロップダウンを開き、閉じているボタンの背景が開いている色であること。
#[track_caller]
fn assert_opens_pressed(fixture: &mut Fixture, rect: Rect, what: &str) {
    fixture.click_at(rect.center());
    fixture.harness.remove_cursor();
    fixture.harness.run();
    assert!(
        egui::Popup::is_any_open(&fixture.harness.ctx),
        "{what}: 一覧が開いている"
    );
    let fills: Vec<Color32> = painted_shapes(&fixture.harness)
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if near(shape.rect, rect) && shape.fill.a() > 0 => Some(shape.fill),
            _ => None,
        })
        .collect();
    assert_eq!(fills, [PRESSED], "{what}: 開いている選択の背景");
}

#[test]
fn r8_a_dropdown_in_the_front_window_keeps_the_open_color() {
    let mut fixture = loaded_fixture("rw-combo", 1.0);
    (AUDIO.1)(&mut fixture);
    let frame = window_frame(&fixture.harness, AUDIO.0);
    let combo = first_combo(&fixture.harness, frame);
    assert_opens_pressed(&mut fixture, combo, "別ウィンドウの中");
}

#[test]
fn r8_the_toolbar_dropdown_keeps_the_open_color_and_the_style_is_unchanged() {
    for (title, open) in WINDOWS {
        let mut fixture = loaded_fixture("rw-style", 1.0);
        let before = fixture.harness.ctx.global_style();
        open(&mut fixture);
        assert!(
            fixture.harness.ctx.global_style() == before,
            "{title}: 共通の Style は前と同じ"
        );
        let toolbar = must(fixture.app().layout().toolbar, "toolbar");
        let combo = first_combo(&fixture.harness, toolbar);
        assert_opens_pressed(&mut fixture, combo, title);
        assert!(
            fixture.harness.ctx.global_style() == before,
            "{title}: 一覧を開いた後の共通の Style"
        );
    }
}

// ---- 確認のダイアログ ----

/// アプリと同じ書体と配色で、ダイアログだけを描く画面。
fn dialog_scene(mut show: impl FnMut(&egui::Context) + 'static) -> Harness<'static, ()> {
    let builder = with_app_fonts(Harness::builder().with_size(vec2(1280.0, 720.0)));
    let mut harness = builder.build_ui(move |ui| show(ui.ctx()));
    theme::apply(&harness.ctx);
    harness.run();
    harness
}

/// 6 つの確認のダイアログの名前、画面、ボタンの名前 (左から)。
fn dialogs() -> Vec<(&'static str, Harness<'static, ()>, Vec<&'static str>)> {
    let path = std::path::Path::new("song.voxproj");
    let leftover = vox_core::LeftoverSession {
        folder: PathBuf::new(),
        saved_at: 0,
        project_path: None,
    };
    let mut target = ManualOverwriteTarget::AllNotes;
    vec![
        (
            "変更の保存",
            dialog_scene(|ctx| {
                confirm_dialog::unsaved_changes(ctx);
            }),
            vec!["保存する", "保存しない", "キャンセル"],
        ),
        (
            "プロジェクトの上書き",
            dialog_scene(move |ctx| {
                confirm_dialog::overwrite(ctx, path);
            }),
            vec!["上書きする", "キャンセル"],
        ),
        (
            "書き出し先の上書き",
            dialog_scene(|ctx| {
                confirm_dialog::overwrite_export(ctx, Path::new("mix.wav"));
            }),
            vec!["上書きする", "キャンセル"],
        ),
        (
            "見つからないプロジェクト",
            dialog_scene(move |ctx| {
                confirm_dialog::missing_recent_project(ctx, path);
            }),
            vec!["一覧から消す", "残す"],
        ),
        (
            "手で直した値の上書き",
            dialog_scene(move |ctx| {
                let counts = ManualOverwriteCounts {
                    all: 3,
                    selected: 1,
                };
                confirm_dialog::manual_overwrite(ctx, &mut target, counts);
            }),
            vec!["消して補正する", "キャンセル"],
        ),
        (
            "復旧の提案",
            dialog_scene(move |ctx| {
                recovery_dialog::show(ctx, &leftover, 0);
            }),
            vec!["復旧する", "破棄する"],
        ),
    ]
}

/// ダイアログの枠と中身 (上から、左から)。
#[track_caller]
fn dialog_parts(harness: &Harness<'_, ()>, what: &str) -> (Rect, Vec<Part>) {
    let found = frames(&painted_shapes(harness));
    assert_eq!(found.len(), 1, "{what}: 枠");
    let frame = found[0];
    let mut parts = parts_in(harness, frame);
    parts.sort_by(|a, b| {
        a.rect
            .top()
            .total_cmp(&b.rect.top())
            .then(a.rect.left().total_cmp(&b.rect.left()))
    });
    (frame, parts)
}

#[test]
fn r8_the_six_dialogs_have_the_frame_the_margins_and_the_same_backdrop() {
    for (what, harness, _) in dialogs() {
        let shapes = painted_shapes(&harness);
        let (frame, parts) = dialog_parts(&harness, what);
        assert_shadow(&shapes, frame, what);
        let content = union(&parts);
        assert_px(content.left() - frame.left(), 25.0, &format!("{what}: 左"));
        assert_px(content.top() - frame.top(), 25.0, &format!("{what}: 上"));
        assert_px(
            frame.right() - content.right(),
            25.0,
            &format!("{what}: 右"),
        );
        assert_px(
            frame.bottom() - content.bottom(),
            25.0,
            &format!("{what}: 下"),
        );
        let screen = harness.ctx.content_rect();
        let backdrops: Vec<Color32> = shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Rect(shape) if near(shape.rect, screen) && shape.fill.a() > 0 => {
                    Some(shape.fill)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            backdrops,
            [Color32::from_black_alpha(100)],
            "{what}: 後ろの暗さ"
        );
    }
}

#[test]
fn r8_the_dialog_buttons_are_16_px_below_the_text_and_8_px_apart() {
    for (what, harness, names) in dialogs() {
        let (_, parts) = dialog_parts(&harness, what);
        let split = parts.len() - names.len();
        let (above, buttons) = parts.split_at(split);
        let found: Vec<&str> = buttons.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(found, names, "{what}: ボタン");
        let text_bottom = union(above).bottom();
        for button in buttons {
            assert_px(
                button.rect.top() - text_bottom,
                16.0,
                &format!("{what}: 「{}」の上", button.name),
            );
        }
        for pair in buttons.windows(2) {
            assert_px(
                pair[1].rect.left() - pair[0].rect.right(),
                8.0,
                &format!("{what}: 「{}」の左", pair[1].name),
            );
        }
    }
}

#[test]
fn r8_the_manual_overwrite_dialog_keeps_its_gaps() {
    let (what, harness, _) = dialogs().swap_remove(4);
    let (_, parts) = dialog_parts(&harness, what);
    let roles: Vec<Role> = parts.iter().map(|part| part.role).collect();
    assert_eq!(
        roles,
        [
            Role::Label,
            Role::Label,
            Role::RadioButton,
            Role::RadioButton,
            Role::Button,
            Role::Button
        ],
        "{what}: 中身"
    );
    let gap = |above: usize, below: usize| parts[below].rect.top() - parts[above].rect.bottom();
    assert_px(gap(0, 1), 12.0, "問いと説明の間");
    assert_px(gap(1, 2), 12.0, "説明とラジオの間");
    assert_px(gap(2, 3), 4.0, "ラジオの間");
    assert_px(gap(3, 4), 16.0, "ラジオとボタンの間");
}
