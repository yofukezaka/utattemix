//! 大きくなった部品と文字を画面に収めること (feature doc f189 の R12〜R15)。
//!
//! 期待値は design doc の `### 画面ごとの調整` の literal と、測った値の関係。 画面は 1280x720 (論理ピクセル) で、
//! 表示倍率は 100%・125%・150%。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use egui::Rect;
use egui::accesskit::Role;
use egui::epaint::TextShape;
use vox_core::{
    FrameOffset, GridPosition, KeyMode, LeftoverSession, MusicalKey, Seconds, SongKey,
    VocalPosition, VocalPositionKind,
};

use super::fonts_layout::{SCALES, report_missing_app_fonts, screen_fixture};
use super::guide::must_part;
use super::vocal_editor::{note_a, note_b};
use super::*;
use crate::auto_correction::{CorrectionRequest, CorrectionStrength, TimingStrength};
use crate::availability::Availability;
use crate::confirm_dialog::{self, ManualOverwriteCounts, ManualOverwriteTarget};
use crate::error_window::ErrorWindow;
use crate::export_window::{ExportView, ExportWindow};
use crate::guide::{
    self, AlignmentAction, AlignmentHead, AlignmentRow, AlignmentStep, CorrectionView,
    CoverVocalStep, ExportStep, GuideOutput, GuideStage, GuideView, KaraokeStep, StatusLine,
};
use crate::note_section::ScaleView;
use crate::recovery_dialog;
use crate::test_shapes::painted_shapes;
use crate::toolbar::{self, ToolbarState};

const SCREEN: egui::Vec2 = egui::Vec2::new(1280.0, 720.0);
/// 位置の比較で許す、浮動小数点の丸め (px)。
const TOLERANCE: f32 = 0.05;
/// egui が文字の幅と位置を画素に丸めて、余白の端を超えうる量 (px)。
const PIXEL_ROUNDING: f32 = 0.5;
const BORDER: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);

const APPLY_SELECTED: &str = "選択を補正";
const CLEAR_SELECTED: &str = "選択の補正を消す";

fn screen_rect() -> Rect {
    Rect::from_min_size(Pos2::ZERO, SCREEN)
}

/// 描いた文字と、その切り抜き。
fn clipped_texts<State>(harness: &Harness<'_, State>) -> Vec<(Rect, TextShape)> {
    fn flatten(clip: Rect, shape: &Shape, out: &mut Vec<(Rect, TextShape)>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| flatten(clip, shape, out)),
            Shape::Text(text) => out.push((clip, text.clone())),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &harness.output().shapes {
        flatten(clipped.clip_rect, &clipped.shape, &mut out);
    }
    out
}

/// 部品 (ボタン、選択、チェック、ラジオ、スライダー、文) の (役割、名前、矩形)。
fn part_nodes<State>(harness: &Harness<'_, State>) -> Vec<(Role, String, Rect)> {
    harness
        .root()
        .children_recursive()
        .filter_map(|node| {
            let access = node.accesskit_node();
            let role = access.role();
            let is_part = matches!(
                role,
                Role::Label
                    | Role::Button
                    | Role::ComboBox
                    | Role::CheckBox
                    | Role::RadioButton
                    | Role::Slider
            );
            if !is_part || access.bounding_box().is_none() {
                return None;
            }
            let name = access.label().or(access.value()).unwrap_or_default();
            (!(role == Role::Label && name.is_empty())).then(|| (role, name, node.rect()))
        })
        .collect()
}

/// どの部品も画面の中にあり、描いた文字が、切り抜きと画面の中にあって省略されていないこと。 `scrolled` が真の文は、
/// スクロールして見る領域の中身なので、切り抜きの判定から除く。
#[track_caller]
fn assert_all_inside_the_screen<State>(
    harness: &Harness<'_, State>,
    scrolled: impl Fn(&str) -> bool,
    what: &str,
) {
    let screen = screen_rect().expand(TOLERANCE);
    for (role, name, rect) in part_nodes(harness) {
        assert!(
            scrolled(&name) || screen.contains_rect(rect),
            "{what}: {role:?}「{name}」{rect:?} は画面の中"
        );
    }
    for (clip, text) in clipped_texts(harness) {
        let content = text.galley.text();
        let rect = text.visual_bounding_rect();
        if !rect.is_positive() || scrolled(content) {
            continue;
        }
        assert!(!text.galley.elided, "{what}: 「{content}」を省かない");
        assert!(
            screen.contains_rect(rect) && clip.expand(TOLERANCE).contains_rect(rect),
            "{what}: 「{content}」{rect:?} が切れない (切り抜き {clip:?})"
        );
    }
}

/// 1280x720 の画面全体に `show` を描く (周りの余白なし)。
fn pure_screen(
    pixels_per_point: f32,
    mut show: impl FnMut(&mut egui::Ui) + 'static,
) -> Harness<'static, ()> {
    let builder = with_app_fonts(
        Harness::builder()
            .with_size(SCREEN)
            .with_pixels_per_point(pixels_per_point),
    );
    let mut harness = builder.build_ui(move |ui| {
        let screen = ui.ctx().content_rect();
        let mut root = ui.new_child(egui::UiBuilder::new().max_rect(screen));
        root.set_clip_rect(screen);
        show(&mut root);
    });
    harness.run_steps(4);
    harness
}

// ---- R12: 「詳細」の欄の高さ ----

/// 「音符」の欄 (253 px) と「自動補正」の欄 (ボタンが 1 行なら 171 px、2 段なら 209 px) は、3 つの表示倍率の
/// すべてで下の部品の下に 8 px 以上が残る最小の高さ (1 px 低いと、どれかの表示倍率で 8 px を下回る)。 余白は、
/// 描いた区切りの線と右ペインの下端から測る。
#[test]
fn r12_the_detail_sections_are_the_smallest_heights_that_keep_8_px_below() {
    let mut note_margins = Vec::new();
    for (narrow, auto_height) in [(false, 171.0), (true, 209.0)] {
        let mut auto_margins = Vec::new();
        let mut heights = Vec::new();
        for pixels_per_point in SCALES {
            let what = format!("表示倍率 {pixels_per_point}、最小の幅 {narrow}");
            let mut fixture = screen_fixture("r12-heights", pixels_per_point);
            fixture.load_and_select("a.wav", 44100, 44100);
            fixture.show_detail();
            if narrow {
                fixture.narrow_side_pane();
            }
            let side = must(fixture.app().layout().side_pane, "side_pane");
            // 欄の上端の区切りの線。 下の 2 本が「音符」と「自動補正」の欄の上端
            let mut lines: Vec<f32> = painted_shapes(&fixture.harness)
                .into_iter()
                .filter_map(|shape| match shape {
                    Shape::LineSegment { points, stroke }
                        if stroke.color == BORDER
                            && points[0].y == points[1].y
                            && (points[0].x - side.left()).abs() <= 1.0
                            && (points[1].x - side.right()).abs() <= 1.0 =>
                    {
                        Some(points[0].y)
                    }
                    _ => None,
                })
                .collect();
            lines.sort_by(f32::total_cmp);
            assert!(lines.len() >= 2, "{what}: 区切りの線 {lines:?}");
            let (note_top, auto_top) = (lines[lines.len() - 2], lines[lines.len() - 1]);
            let onsets = must_part(fixture.side_part(Role::CheckBox, "発音位置を直す")).0;
            let clear = must_part(fixture.side_part(Role::Button, CLEAR_SELECTED)).0;
            note_margins.push(auto_top - onsets.bottom());
            auto_margins.push(side.bottom() - clear.bottom());
            heights.push((auto_top - note_top, side.bottom() - auto_top));
        }
        assert_smallest_margin("「自動補正」", &auto_margins);
        for (note, auto) in &heights {
            assert!(
                (note - 253.0).abs() <= TOLERANCE && (auto - auto_height).abs() <= TOLERANCE,
                "欄の高さ (音符、自動補正) {heights:?}"
            );
        }
    }
    assert_smallest_margin("「音符」", &note_margins);
}

/// 欄の下の余白 `margins` の最小が、8 px 以上で 9 px 未満であること。
#[track_caller]
fn assert_smallest_margin(name: &str, margins: &[f32]) {
    let smallest = margins.iter().copied().fold(f32::INFINITY, f32::min);
    assert!(
        smallest >= 8.0 - TOLERANCE,
        "{name}の欄の下の余白 {margins:?} は 8 px 以上"
    );
    assert!(
        smallest < 9.0 - TOLERANCE,
        "{name}の欄の下の余白 {margins:?} は、欄を 1 px 低くすると 8 px を下回る"
    );
}

/// 「詳細」のボタン (「再リンク」と、「自動補正」の欄の 2 つ) は、どれも押せる。
#[test]
fn r12_every_detail_button_can_be_pressed() {
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let mut fixture = screen_fixture("r12-press", pixels_per_point);
        fixture.load_wav("a.wav", 48000, 480_000);
        let project = fixture.save_as("r12");
        fixture.file_item("新規プロジェクト");
        fixture.wait_reopen();
        std::fs::remove_file(fixture.tmp.path().join("a.wav")).unwrap();
        fixture.open_dir(&project);
        fixture.click_row(0);
        fixture.install_analysis(vec![note_a(), note_b()], None);
        fixture.show_detail();
        fixture.select_notes_of(0, &[1, 2]);
        fixture.harness.run();

        let inspector = must(fixture.app().layout().inspector, "inspector");
        let relink = must_part(fixture.side_part(Role::Button, "再リンク")).0;
        assert!(inspector.contains_rect(relink), "{what}: {relink:?}");
        fixture.dialog.push(None);
        fixture.click_at(relink.center());
        fixture.harness.run_steps(3);
        assert_eq!(
            fixture.dialog.answers.lock().unwrap().len(),
            0,
            "{what}: 「再リンク」で、ファイルの選択が開く"
        );

        for label in [APPLY_SELECTED, CLEAR_SELECTED] {
            let history = fixture.history();
            fixture.press_detail(label);
            assert_eq!(fixture.history(), history + 1, "{what}: 「{label}」が効く");
        }
    }
}

// ---- R13: 画面の外に出ない ----

/// ツールバーは、キー、小節、BPM が最も長いときも、左右の部品が重ならず、画面の中にある。
#[test]
fn r13_the_toolbar_with_the_longest_texts_fits_the_screen() {
    let longest = MusicalKey::ALL
        .into_iter()
        .max_by_key(|key| key.name().len())
        .unwrap();
    assert_eq!(toolbar::format_bpm(Some(400.0), true), "400 BPM 推定");
    assert_eq!(
        toolbar::format_bar_beat(Some(GridPosition {
            bar: Some(999),
            beat: 6,
        })),
        "999 小節 6 拍"
    );
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let state = ToolbarState {
            undo: Availability::ENABLED,
            redo: Availability::ENABLED,
            playing: true,
            looping: true,
            position: "99:59.999".to_string(),
            bar_beat: "999 小節 6 拍".to_string(),
            bpm: "400 BPM 推定".to_string(),
            time_signature: "6/8",
            tempo_window_open: true,
            key: SongKey {
                detected: Some([longest, longest, longest]),
                manual: None,
            },
            compare_target: vox_core::CompareTarget::Uncorrected,
            split_compare: true,
        };
        let harness = pure_screen(pixels_per_point, move |ui| {
            egui::Panel::top("toolbar").show(ui, |ui| toolbar::show(ui, &state));
        });
        assert_all_inside_the_screen(&harness, |_| false, &what);
        let key = harness.get_by_role_and_label(Role::ComboBox, "キー").rect();
        let compare = harness.get_by_label("比較して聴く").rect();
        assert!(
            key.right() <= compare.left(),
            "{what}: キー {key:?} と比較の部品 {compare:?} が重ならない"
        );
    }
}

/// 書き出しの勧めの欄が最も高いとき (上限まで) も、ウィンドウとボタンは画面の中にある。
#[test]
fn r13_the_export_window_with_the_tallest_notices_fits_the_screen() {
    let lines: Vec<String> = (0..12)
        .map(|index| {
            format!("「トラック {index}」の解析がまだ終わっていません。 終わってから書き出すのをおすすめします。")
        })
        .collect();
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let view = ExportView {
            selection: None,
            loop_range: None,
            match_rate: None,
            analyzing: lines.clone(),
            refusal: lines.clone(),
            enabled: true,
        };
        let mut window = ExportWindow::default();
        let mut opened = false;
        let harness = pure_screen(pixels_per_point, move |ui| {
            if !opened {
                window.open(ui.ctx());
                opened = true;
            }
            window.show(ui.ctx(), &view);
        });
        let rect = harness
            .get_by_role_and_label(Role::Window, "MIX 音源を書き出す")
            .rect();
        assert!(
            screen_rect().expand(TOLERANCE).contains_rect(rect),
            "{what}: ウィンドウ {rect:?} は画面の中"
        );
        // 勧めの欄の中身は、欄の中でスクロールする
        assert_all_inside_the_screen(
            &harness,
            |text| lines.iter().any(|line| line == text),
            &what,
        );
        let closing = harness.get_by_role_and_label(Role::Button, "閉じる").rect();
        assert!(screen_rect().contains_rect(closing), "{what}: {closing:?}");
    }
}

// ---- f190 T6: 書き出しの画面のボタンの上の間 ----

/// 書き出しの画面の、ディザのチェックの名前。
const DITHER_CHECK: &str = "小さな音のざらつきを抑える（ディザ）";

/// 勧めの文と、書き出せない理由の文。
type Notices = (Vec<String>, Vec<String>);

/// 文を開いたまま替えられる、書き出しの画面だけの画面。
fn export_gap_screen(pixels_per_point: f32) -> (Harness<'static, ()>, Rc<RefCell<Notices>>) {
    let notices = Rc::new(RefCell::new(Notices::default()));
    let shown = Rc::clone(&notices);
    let mut window = ExportWindow::default();
    let mut opened = false;
    let harness = pure_screen(pixels_per_point, move |ui| {
        if !opened {
            window.open(ui.ctx());
            opened = true;
        }
        let (analyzing, refusal) = shown.borrow().clone();
        let view = ExportView {
            selection: None,
            loop_range: None,
            match_rate: None,
            analyzing,
            refusal,
            enabled: true,
        };
        window.show(ui.ctx(), &view);
    });
    (harness, notices)
}

/// 行の数が `rows` の文を 1 つずつ並べる。 どの文も、ほかと違う。
fn notices_of_rows(rows: &[usize]) -> Vec<String> {
    rows.iter()
        .enumerate()
        .map(|(index, &count)| {
            (0..count)
                .map(|row| format!("理由 {index}-{row}"))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect()
}

#[track_caller]
fn assert_gap(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= PIXEL_ROUNDING,
        "{what}: {actual} は {expected} のはず"
    );
}

/// 文を `notices` にして描き直し、(ディザのチェックの下端, 文の矩形, ボタンの上端, ウィンドウの高さ) を返す。
/// 文の矩形は、欄で切る前のもの。
#[track_caller]
fn show_notices(
    harness: &mut Harness<'_, ()>,
    shared: &RefCell<Notices>,
    notices: Notices,
) -> (f32, Vec<Rect>, f32, f32) {
    let lines: Vec<String> = notices.0.iter().chain(&notices.1).cloned().collect();
    *shared.borrow_mut() = notices;
    harness.run_steps(4);
    let parts = part_nodes(harness);
    let rect_of = |name: &str| {
        let found: Vec<Rect> = parts
            .iter()
            .filter(|(_, part, _)| part == name)
            .map(|(_, _, rect)| *rect)
            .collect();
        assert_eq!(found.len(), 1, "「{name}」");
        found[0]
    };
    let window = harness
        .get_by_role_and_label(Role::Window, "MIX 音源を書き出す")
        .rect();
    (
        rect_of(DITHER_CHECK).bottom(),
        lines.iter().map(|line| rect_of(line)).collect(),
        rect_of("書き出す…").top(),
        window.height(),
    )
}

/// ボタンの行の上は、文の有無と量によらず 24 px。 欄の中がスクロールするときは、欄の下端から測る。
#[test]
fn t6_the_buttons_of_the_export_window_are_24_px_below_whatever_is_above() {
    report_missing_app_fonts(
        "t6_the_buttons_of_the_export_window_are_24_px_below_whatever_is_above",
    );
    // (表示倍率, 欄の中身が 140 px のすぐ下になる文の行の数, すぐ上になる文の行の数)。 1 行の高さは 19 px、
    // 18.40625 px、18.65625 px で、文の間は 4 px。 中身はどの表示倍率でも 140 px と等しくできない。
    // 行の数の組み合わせは、先頭の書体が Segoe UI のときの行の高さを前提にする
    let limits: [(f32, &[usize], &[usize]); 3] = [
        (1.0, &[4, 3], &[3, 2, 2]),
        (1.25, &[3, 2, 2], &[2, 2, 2, 1]),
        (1.5, &[3, 2, 2], &[2, 2, 2, 1]),
    ];
    assert_eq!(limits.map(|(scale, _, _)| scale), SCALES);
    for (pixels_per_point, below, above) in limits {
        let what = |case: &str| format!("表示倍率 {pixels_per_point}、{case}");
        let (mut harness, shared) = export_gap_screen(pixels_per_point);

        let (note, _, button, _) = show_notices(&mut harness, &shared, Notices::default());
        assert_gap(button - note, 24.0, &what("文なし"));

        let analyzing = vec!["解析の途中です。".to_string()];
        let refusal = vec!["書き出せません。".to_string()];
        for (case, notices) in [
            ("勧めだけ", (analyzing.clone(), Vec::new())),
            ("理由だけ", (Vec::new(), refusal.clone())),
            ("勧めと理由", (analyzing.clone(), refusal.clone())),
        ] {
            let (note, lines, button, _) = show_notices(&mut harness, &shared, notices);
            let what = what(case);
            assert_gap(lines[0].top() - note, 4.0, &format!("{what}: 欄の上"));
            assert_gap(
                button - lines[lines.len() - 1].bottom(),
                24.0,
                &format!("{what}: ボタンの上"),
            );
        }

        // 欄の最大の高さ (140 px) の手前: 欄の中身がすべて見え、最後の文の下端から測れる
        let notices = (Vec::new(), notices_of_rows(below));
        let (note, lines, button, _) = show_notices(&mut harness, &shared, notices);
        let what_below = what("欄の中身が 140 px のすぐ下");
        let height = lines[lines.len() - 1].bottom() - lines[0].top();
        assert!(
            (136.0..=140.0).contains(&height),
            "{what_below}: 前提の中身の高さ {height}"
        );
        assert_gap(
            button - lines[lines.len() - 1].bottom(),
            24.0,
            &format!("{what_below}: ボタンの上"),
        );
        assert_gap(
            button - note,
            4.0 + height + 24.0,
            &format!("{what_below}: チェックの下からボタンの上まで"),
        );

        // 超えるとスクロールし、欄の下端は 140 px で止まる
        let notices = (Vec::new(), notices_of_rows(above));
        let (note, lines, button, _) = show_notices(&mut harness, &shared, notices);
        let what_above = what("欄の中身が 140 px を超える");
        let height = lines[lines.len() - 1].bottom() - lines[0].top();
        assert!(
            height > 140.5 && height <= 143.0,
            "{what_above}: 前提の中身の高さ {height}"
        );
        assert_gap(
            button - note,
            168.0,
            &format!("{what_above}: 説明の下からボタンの上まで"),
        );

        // 開いたまま文を出して消しても、間は 24 px のままで、ウィンドウの高さだけが変わる
        let (mut harness, shared) = export_gap_screen(pixels_per_point);
        let (note, _, button, first_height) =
            show_notices(&mut harness, &shared, Notices::default());
        assert_gap(button - note, 24.0, &what("出す前"));
        let notices = (analyzing.clone(), Vec::new());
        let (_, lines, button, shown_height) = show_notices(&mut harness, &shared, notices);
        assert_gap(button - lines[0].bottom(), 24.0, &what("出している間"));
        assert!(
            shown_height > first_height + 1.0,
            "{}: ウィンドウの高さ {first_height} → {shown_height}",
            what("出している間")
        );
        let (note, _, button, last_height) =
            show_notices(&mut harness, &shared, Notices::default());
        assert_gap(button - note, 24.0, &what("消した後"));
        assert_gap(
            last_height,
            first_height,
            &what("消した後のウィンドウの高さ"),
        );
    }
}

/// 長い日本語の名前と、長いパス。
fn long_path() -> PathBuf {
    PathBuf::from(format!(
        "C:\\{}\\{}.voxproj",
        "とても長いフォルダの名前".repeat(8),
        "a".repeat(100)
    ))
}

/// 「エラー」ウィンドウと 5 つの確認のダイアログは、長い名前やパスでも、文が折り返して画面に収まる。
#[test]
fn r13_the_error_window_and_the_dialogs_with_long_paths_fit_the_screen() {
    type Show = Box<dyn FnMut(&egui::Context)>;
    let scenes = || -> Vec<(&'static str, &'static str, Show)> {
        let mut errors = ErrorWindow::default();
        errors.push(format!(
            "「{}」を読み込めませんでした。",
            long_path().display()
        ));
        let mut target = ManualOverwriteTarget::AllNotes;
        let leftover = LeftoverSession {
            folder: long_path(),
            saved_at: 0,
            project_path: Some(long_path()),
        };
        vec![
            (
                "エラー",
                "閉じる",
                Box::new(move |ctx: &egui::Context| errors.show(ctx, false)) as Show,
            ),
            (
                "プロジェクトの上書き",
                "上書きする",
                Box::new(|ctx: &egui::Context| {
                    let _ = confirm_dialog::overwrite(ctx, &long_path());
                }),
            ),
            (
                "書き出し先の上書き",
                "上書きする",
                Box::new(|ctx: &egui::Context| {
                    let _ = confirm_dialog::overwrite_export(ctx, &long_path());
                }),
            ),
            (
                "一覧から消す",
                "一覧から消す",
                Box::new(|ctx: &egui::Context| {
                    let _ = confirm_dialog::missing_recent_project(ctx, &long_path());
                }),
            ),
            (
                "手で直した値の上書き",
                "消して補正する",
                Box::new(move |ctx: &egui::Context| {
                    let counts = ManualOverwriteCounts {
                        all: 123_456,
                        selected: 123_456,
                    };
                    let _ = confirm_dialog::manual_overwrite(ctx, &mut target, counts);
                }),
            ),
            (
                "復旧",
                "復旧する",
                Box::new(move |ctx: &egui::Context| {
                    let _ = recovery_dialog::show(ctx, &leftover, 0);
                }),
            ),
        ]
    };
    for pixels_per_point in SCALES {
        for (scene, button, mut show) in scenes() {
            let what = format!("表示倍率 {pixels_per_point} の「{scene}」");
            let harness = pure_screen(pixels_per_point, move |ui| show(ui.ctx()));
            let button = harness.get_by_role_and_label(Role::Button, button).rect();
            assert!(
                screen_rect().contains_rect(button),
                "{what}: ボタン {button:?}"
            );
            assert_all_inside_the_screen(&harness, |_| false, &what);
        }
    }
}

// ---- ガイドだけを描く画面 ----

/// ガイドに出す値。
#[derive(Clone)]
pub(super) struct GuideScene {
    pub(super) stage: GuideStage,
    pub(super) cover: CoverVocalStep,
    pub(super) karaoke: KaraokeStep,
    pub(super) alignment: Option<AlignmentRow>,
    pub(super) alignment_availability: Availability,
    pub(super) export_result: Option<String>,
}

impl Default for GuideScene {
    fn default() -> Self {
        Self {
            stage: GuideStage::Basic,
            cover: CoverVocalStep::NoVocal,
            karaoke: KaraokeStep::NoKaraoke,
            alignment: None,
            alignment_availability: Availability::ENABLED,
            export_result: None,
        }
    }
}

/// ガイドを、左上から幅 `width` で描く画面。 縦はスクロールしない高さにする。
pub(super) struct GuideScreen {
    width: f32,
    /// 押された操作の名前 (`GuideOutput` の欄)。
    pub(super) pressed: Rc<RefCell<Vec<&'static str>>>,
}

fn record(output: &GuideOutput, pressed: &mut Vec<&'static str>) {
    let flags = [
        (output.load_requested, "load"),
        (output.karaoke_load_requested, "karaoke_load"),
        (output.karaoke_analysis_requested, "analyze"),
        (output.notes_analysis_requested, "notes"),
        (output.alignment_requested, "align"),
        (output.position_choice.is_some(), "position"),
        (output.correction == Some(CorrectionRequest::Apply), "apply"),
        (output.correction == Some(CorrectionRequest::Clear), "clear"),
        (output.key_choice.is_some(), "key"),
        (output.export_requested, "export"),
        (output.open_export_folder, "folder"),
    ];
    pressed.extend(
        flags
            .into_iter()
            .filter(|(set, _)| *set)
            .map(|(_, name)| name),
    );
}

pub(super) fn guide_screen(
    pixels_per_point: f32,
    width: f32,
    scene: GuideScene,
) -> Harness<'static, GuideScreen> {
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let mut strength = CorrectionStrength::default();
    let mut timing_strength = TimingStrength::default();
    let mut snap = true;
    let mut beat = true;
    let mut unit = vox_core::SnapUnit::SixteenthTriplet;
    let mut stage = scene.stage;
    let builder = with_app_fonts(
        Harness::builder()
            .with_size(vec2(600.0, 1400.0))
            .with_pixels_per_point(pixels_per_point),
    );
    let mut harness = builder.build_ui_state(
        move |ui, screen: &mut GuideScreen| {
            let full = ui.ctx().content_rect();
            let mut root = ui.new_child(egui::UiBuilder::new().max_rect(full));
            root.set_clip_rect(full);
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(screen.width, 1400.0));
            let key = MusicalKey::new(1, KeyMode::Minor).unwrap();
            let scale = ScaleView {
                availability: crate::availability::Availability::ENABLED,
                modulation_percent: 100,
                drift_percent: 100,
            };
            let output = guide::show(
                &mut root,
                rect,
                &mut stage,
                GuideView {
                    cover: scene.cover,
                    karaoke: scene.karaoke.clone(),
                    karaoke_analysis: crate::availability::Availability::ENABLED,
                    notes_analysis: crate::availability::Availability::ENABLED,
                    alignment: AlignmentStep {
                        target: None,
                        searching: false,
                        row: scene.alignment.clone(),
                    },
                    alignment_availability: scene.alignment_availability,
                    correction_done: false,
                    load_enabled: true,
                    snap_to_semitone: &mut snap,
                    snap_to_beat: &mut beat,
                    snap_unit: &mut unit,
                    scale: &scale,
                    export: ExportStep {
                        percent: None,
                        result: scene.export_result.clone(),
                        enabled: true,
                    },
                    correction: CorrectionView {
                        key: SongKey {
                            detected: Some([key, key, key]),
                            manual: None,
                        },
                        strength: &mut strength,
                        timing_strength: &mut timing_strength,
                        apply: crate::availability::Availability::ENABLED,
                        clear: crate::availability::Availability::ENABLED,
                        result: Some(&crate::auto_correction::CorrectionResult::Cleared {
                            cleared: 123456,
                            kept: 0,
                        }),
                        notices: Vec::new(),
                    },
                },
            );
            record(&output, &mut screen.pressed.borrow_mut());
        },
        GuideScreen { width, pressed },
    );
    harness.run_steps(3);
    harness
}

pub(super) fn set_guide_width(harness: &mut Harness<'_, GuideScreen>, width: f32) {
    harness.state_mut().width = width;
    harness.run_steps(3);
}

/// 部品の中央を押して離す。
#[track_caller]
fn press(harness: &mut Harness<'_, GuideScreen>, role: Role, label: &str) {
    let center = harness.get_by_role_and_label(role, label).rect().center();
    harness.hover_at(center);
    harness.drag_at(center);
    harness.drop_at(center);
    harness.run_steps(3);
}

/// チェックと選択肢の、選ばれているかの状態。
#[track_caller]
fn toggled(harness: &Harness<'_, GuideScreen>, role: Role, label: &str) -> Option<bool> {
    harness
        .get_by_role_and_label(role, label)
        .accesskit_node()
        .toggled()
        .map(|toggled| toggled == egui::accesskit::Toggled::True)
}

/// 描いた文が `text` のもの。 ちょうど 1 つ。
#[track_caller]
pub(super) fn painted_text<State>(harness: &Harness<'_, State>, text: &str) -> TextShape {
    let found: Vec<TextShape> = clipped_texts(harness)
        .into_iter()
        .map(|(_, shape)| shape)
        .filter(|shape| shape.galley.text() == text)
        .collect();
    assert_eq!(found.len(), 1, "「{text}」を描いている");
    found[0].clone()
}

// ---- R14: ①-2 の文 ----

const COVER_TITLE: &str = "歌ってみたボーカルを読み込む";
const NEXT_SENTENCE: &str = "位置は合っています";

/// ①-2 の歌い出しの行を、文だけの行にして、次の行にする場面。
fn cover_scene(cover: CoverVocalStep) -> GuideScene {
    GuideScene {
        cover,
        alignment: Some(AlignmentRow {
            head: Some(AlignmentHead::Status(StatusLine::State(
                NEXT_SENTENCE.to_string(),
            ))),
            positions: Vec::new(),
            button: None,
            kept_by_hand: false,
        }),
        ..GuideScene::default()
    }
}

#[test]
fn r14_the_longest_sentences_wrap_below_the_button_without_cutting() {
    report_missing_app_fonts("r14_the_longest_sentences_wrap_below_the_button_without_cutting");
    for pixels_per_point in SCALES {
        for width in [280.0, 200.0] {
            for (cover, sentence) in [
                (CoverVocalStep::Analyzed { notes: 12345 }, "音符数 12345"),
                (
                    CoverVocalStep::Analyzing { percent: 100 },
                    "音符に分けています… 100%",
                ),
            ] {
                let what = format!("表示倍率 {pixels_per_point}、幅 {width}、「{sentence}」");
                let harness = guide_screen(pixels_per_point, width, cover_scene(cover));
                let text = painted_text(&harness, sentence);
                assert!(!text.galley.elided, "{what}: 省かない");
                let painted = text.visual_bounding_rect();
                let label = harness.get_by_label(sentence).rect();
                let button = harness
                    .get_by_role_and_label(Role::Button, "＋ 追加")
                    .rect();
                // 手順の題の行は 28 px で、題はその中央
                let title_bottom = harness.get_by_label(COVER_TITLE).rect().center().y + 14.0;
                let next = harness.get_by_label(NEXT_SENTENCE).rect();
                assert!(
                    button.bottom() <= label.top() + TOLERANCE,
                    "{what}: 文 {label:?} はボタン {button:?} の下"
                );
                for (name, rect) in [("文", painted), ("ボタン", button)] {
                    assert!(
                        rect.top() >= title_bottom - TOLERANCE
                            && rect.bottom() <= next.top() + TOLERANCE,
                        "{what}: {name} {rect:?} は、題の行 (下端 {title_bottom}) と次の行 {next:?} の間"
                    );
                    assert!(
                        rect.right() <= width - 8.0 + PIXEL_ROUNDING,
                        "{what}: {name} {rect:?} は右の余白の内側"
                    );
                }
            }
        }
    }
}

/// 文の幅が、題の左端から右の余白までの幅と同じなら 1 行、それより狭いと 2 行になる。 egui は文字の幅が 0.5 px まで
/// 超えても折り返さず、折り返すかは画素に丸めた字の位置で決める (書体と表示倍率で、画素 1 つ分までずれる) ので、境の
/// 両側は、ちょうどの幅の 1 px 上と 2 px 下で確かめる。
#[test]
fn r14_the_sentence_takes_one_line_when_its_width_equals_the_room() {
    report_missing_app_fonts("r14_the_sentence_takes_one_line_when_its_width_equals_the_room");
    let sentence = "音符数 12345";
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let cover = CoverVocalStep::Analyzed { notes: 12345 };
        let mut harness = guide_screen(pixels_per_point, 480.0, cover_scene(cover));
        let text = painted_text(&harness, sentence);
        assert_eq!(text.galley.rows.len(), 1, "{what}: 広ければ 1 行");
        // 左端から文まで、文、右の余白 8 px
        let exact = text.pos.x + text.galley.size().x + 8.0;
        for (width, rows) in [(exact + 1.0, 1), (exact - 2.0, 2)] {
            set_guide_width(&mut harness, width);
            let text = painted_text(&harness, sentence);
            assert_eq!(text.galley.rows.len(), rows, "{what}: 幅 {width}");
            assert!(!text.galley.elided, "{what}: 省かない");
            // 行は文の高さに合わせて伸び、次の行に重ならない
            let next = harness.get_by_label(NEXT_SENTENCE).rect();
            let painted = text.visual_bounding_rect();
            assert!(
                painted.bottom() <= next.top() + TOLERANCE,
                "{what}: 幅 {width}: 文 {painted:?} は次の行 {next:?} の上"
            );
        }
    }
}

// ---- R15: 右ペインが最小の幅 ----

const MIX_BUTTON: &str = "MIX 音源を書き出す…";

/// ガイドの手順の題 (`…` で省いてよい)。
const STEP_TITLES: &[&str] = &[
    "カラオケ音源を読み込む",
    "歌ってみたボーカルを読み込む",
    "ボーカルを自動補正",
    "気になるところを手で直す",
    "MIX 音源を書き出す",
];

/// 最小の幅のガイドで出る部品を、まとめて出す場面。
fn narrowest_scenes() -> [GuideScene; 3] {
    let position = |kind, shift: f64, offset, current| VocalPosition {
        kind,
        shift: Seconds(shift),
        offset: FrameOffset(offset),
        selectable: true,
        current,
    };
    [
        GuideScene {
            cover: CoverVocalStep::Analyzed { notes: 12345 },
            karaoke: KaraokeStep::NotAnalyzed,
            alignment: Some(AlignmentRow {
                head: Some(AlignmentHead::Status(StatusLine::Fix(
                    "自動で合わせられませんでした。ボーカルを大まかな位置へ動かしてから、もう一度試してください",
                ))),
                button: Some(AlignmentAction::Align),
                positions: vec![
                    position(VocalPositionKind::Original, 0.0, 0, true),
                    position(VocalPositionKind::Best, -12.34, -1, false),
                    position(VocalPositionKind::Other, 12.34, 1, false),
                ],
                kept_by_hand: false,
            }),
            ..GuideScene::default()
        },
        // 未解析のボーカル: ①-2 の `音符に分ける` がある
        GuideScene {
            cover: CoverVocalStep::NotAnalyzed,
            ..GuideScene::default()
        },
        GuideScene {
            stage: GuideStage::Export,
            export_result: Some(format!("書き出しました: {}.wav", "a".repeat(40))),
            ..GuideScene::default()
        },
    ]
}

/// 文字を組んだ領域の矩形。 描いた形 (`visual_bounding_rect`) は、書体の字の形の分だけ、この領域から画素 1 つ分まで
/// はみ出すので、左右の余白はこの矩形で確かめる。
fn layout_rect(text: &TextShape) -> Rect {
    text.galley.rect.translate(text.pos.to_vec2())
}

/// 右ペインの中の文と部品が、左右の余白の内側にあること。 文字は省かれず (手順の題を除く)、右ペインの中にある。
/// ボタンの文字は、左右 12 px の内側にある (両端の丸にかからない)。
#[track_caller]
fn assert_inside_the_narrowest_pane<State>(harness: &Harness<'_, State>, what: &str) {
    let nodes = part_nodes(harness);
    assert!(!nodes.is_empty(), "{what}: 部品がある");
    for (role, name, rect) in &nodes {
        // 段階の見出し、`任意`、手順の題は、余白の決まりが違う
        if STEP_TITLES.contains(&name.as_str()) {
            continue;
        }
        assert!(
            rect.left() >= 0.0 && rect.right() <= 200.0 - 8.0 + PIXEL_ROUNDING,
            "{what}: {role:?}「{name}」{rect:?} は右ペインの中"
        );
    }
    for (_, text) in clipped_texts(harness) {
        let content = text.galley.text();
        let rect = text.visual_bounding_rect();
        if !rect.is_positive() || STEP_TITLES.contains(&content) {
            continue;
        }
        assert!(!text.galley.elided, "{what}: 「{content}」を省かない");
        // 描いた形は画素に丸まるので、余白ではなく右ペインの端と比べる (余白は部品の矩形で確かめる)
        assert!(
            rect.left() >= 0.0 && rect.right() <= 200.0,
            "{what}: 「{content}」{rect:?} は右ペインの中"
        );
    }
    // 段階の見出し (`▸`・`▾` で始まる) は、幅いっぱいの行で、丸のボタンではない
    for (role, name, button) in &nodes {
        if *role != Role::Button || name.starts_with(['▸', '▾']) {
            continue;
        }
        for (_, text) in clipped_texts(harness) {
            let rect = layout_rect(&text);
            if text.galley.text() == name && button.contains(rect.center()) {
                assert!(
                    rect.left() >= button.left() + 12.0 - PIXEL_ROUNDING
                        && rect.right() <= button.right() - 12.0 + PIXEL_ROUNDING,
                    "{what}: 「{name}」の文字 {rect:?} は、ボタン {button:?} の丸にかからない"
                );
            }
        }
    }
}

#[test]
fn r15_the_guide_parts_fit_the_narrowest_side_pane_and_can_be_pressed() {
    report_missing_app_fonts("r15_the_guide_parts_fit_the_narrowest_side_pane_and_can_be_pressed");
    for pixels_per_point in SCALES {
        let mut pressed = Vec::new();
        for scene in narrowest_scenes() {
            let what = format!("表示倍率 {pixels_per_point} の {:?}", scene.stage);
            let buttons: &[&str] = match scene.stage {
                GuideStage::Basic if matches!(scene.cover, CoverVocalStep::NotAnalyzed) => {
                    &["音符に分ける"]
                }
                GuideStage::Basic => &[
                    "読み込む…",
                    "テンポとキーを判定する",
                    "＋ 追加",
                    "歌い出しを合わせる",
                    "12340 ms 前",
                    "補正する",
                    "補正を取り消す",
                ],
                _ => &[MIX_BUTTON, "フォルダを開く"],
            };
            let mut harness = guide_screen(pixels_per_point, 200.0, scene);
            assert_inside_the_narrowest_pane(&harness, &what);
            for label in buttons {
                let rect = harness
                    .query_all_by_role_and_label(Role::Button, label)
                    .next()
                    .map(|node| node.rect());
                let rect = must(rect, label);
                harness.hover_at(rect.center());
                harness.drag_at(rect.center());
                harness.drop_at(rect.center());
                harness.run_steps(3);
            }
            pressed.extend(harness.state().pressed.borrow().iter().copied());
        }
        assert_eq!(
            pressed,
            [
                "karaoke_load",
                "analyze",
                "load",
                "align",
                "position",
                "apply",
                "clear",
                "notes",
                "export",
                "folder"
            ],
            "表示倍率 {pixels_per_point}: 押せた操作"
        );
    }
}

/// 最小の幅の ① 基本補正で、チェックボックス、強さの選択肢、キーと合わせる単位の選択、段階の見出しを押せる。
#[test]
fn r15_the_checks_and_selections_in_the_narrowest_side_pane_can_be_pressed() {
    report_missing_app_fonts(
        "r15_the_checks_and_selections_in_the_narrowest_side_pane_can_be_pressed",
    );
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let mut harness = guide_screen(pixels_per_point, 200.0, GuideScene::default());
        assert_inside_the_narrowest_pane(&harness, &what);

        // チェックボックス: 押すと外れる
        for label in ["半音に合わせる", "拍に合わせる"] {
            assert_eq!(toggled(&harness, Role::CheckBox, label), Some(true));
            press(&mut harness, Role::CheckBox, label);
            assert_eq!(
                toggled(&harness, Role::CheckBox, label),
                Some(false),
                "{what}: 「{label}」を押せる"
            );
        }

        // 強さの選択肢: 押したものが選ばれる。 はじめから選ばれている `ふつう` は、ほかを選んだ後に押す
        for label in [
            "弱い",
            "強い",
            "ふつう",
            "タイミングの強さ: しない",
            "タイミングの強さ: 弱い",
            "タイミングの強さ: 強い",
            "タイミングの強さ: ふつう",
        ] {
            assert_eq!(toggled(&harness, Role::Button, label), Some(false));
            press(&mut harness, Role::Button, label);
            assert_eq!(
                toggled(&harness, Role::Button, label),
                Some(true),
                "{what}: 「{label}」を押せる"
            );
        }

        // 選択: 押すと一覧が開き、選べる
        press(&mut harness, Role::ComboBox, "キー");
        // 一覧は高さの上限でスクロールするので、上の方の項目を選ぶ
        press(&mut harness, Role::Button, "キーなし");
        assert_eq!(
            harness.state().pressed.borrow().as_slice(),
            ["key"],
            "{what}: キーを選べる"
        );
        press(&mut harness, Role::ComboBox, "合わせる単位");
        press(&mut harness, Role::Button, "4分");
        let unit = harness
            .get_by_role_and_label(Role::ComboBox, "合わせる単位")
            .accesskit_node()
            .value();
        assert_eq!(unit.as_deref(), Some("4分"), "{what}: 合わせる単位を選べる");

        press(&mut harness, Role::Button, "▸ ② もっと補正");
        assert!(
            harness.query_by_label("▾ ② もっと補正").is_some(),
            "{what}: 段階の見出しを押せる"
        );
    }
}

/// ボタンの文字の幅が使える幅より広くなると、ボタンの中で折り返して高くなる。 egui は文字の幅が 0.5 px まで超えても
/// 折り返さず、位置を画素に丸めるので、境の両側は、ちょうどの幅の 1 px 広い方と 2 px 狭い方で確かめる。
#[test]
fn r15_a_button_wraps_and_grows_when_its_text_is_wider_than_the_room() {
    report_missing_app_fonts("r15_a_button_wraps_and_grows_when_its_text_is_wider_than_the_room");
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let scene = GuideScene {
            stage: GuideStage::Export,
            ..GuideScene::default()
        };
        let mut harness = guide_screen(pixels_per_point, 480.0, scene);
        let button = |harness: &Harness<'_, GuideScreen>| {
            harness
                .get_by_role_and_label(Role::Button, MIX_BUTTON)
                .rect()
        };
        let wide = button(&harness);
        // ボタンの左端から、ボタン、右の余白 8 px
        let exact = wide.right() + 8.0;
        set_guide_width(&mut harness, exact + 1.0);
        assert_eq!(
            painted_text(&harness, MIX_BUTTON).galley.rows.len(),
            1,
            "{what}: 1 px 広い"
        );
        set_guide_width(&mut harness, exact - 2.0);
        let text = painted_text(&harness, MIX_BUTTON);
        assert_eq!(text.galley.rows.len(), 2, "{what}: 2 px 狭い");
        assert!(!text.galley.elided, "{what}: 省かない");
        let narrow = button(&harness);
        assert!(
            narrow.height() > wide.height() && narrow.right() <= exact - 2.0 - 8.0 + TOLERANCE,
            "{what}: {wide:?} → {narrow:?}"
        );
        let rect = layout_rect(&text);
        assert!(
            rect.left() >= narrow.left() + 12.0 - PIXEL_ROUNDING
                && rect.right() <= narrow.right() - 12.0 + PIXEL_ROUNDING,
            "{what}: 文字 {rect:?} はボタン {narrow:?} の丸にかからない"
        );
    }
}

/// アプリの右ペインを最小の幅にしても、ガイドの部品は右ペインの中にある (読み込んだ後の状態を含む)。
#[test]
fn r15_the_guide_of_the_app_fits_the_narrowest_side_pane() {
    for pixels_per_point in SCALES {
        let mut fixture = screen_fixture("r15-guide", pixels_per_point);
        fixture.narrow_side_pane();
        for loaded in [false, true] {
            if loaded {
                fixture.load_wav("a.wav", 48000, 480_000);
                fixture.install_analysis(vec![note_a(), note_b()], None);
            }
            let what = format!("表示倍率 {pixels_per_point}、読み込み {loaded}");
            let side = must(fixture.app().layout().side_pane, "side_pane");
            let guide = must(fixture.app().layout().guide, "guide");
            let nodes: Vec<(Role, String, Rect)> = part_nodes(&fixture.harness)
                .into_iter()
                .filter(|(_, name, rect)| {
                    side.contains(rect.left_center())
                        && !STEP_TITLES.contains(&name.as_str())
                        && rect.top() >= guide.top()
                })
                .collect();
            assert!(!nodes.is_empty(), "{what}: 部品がある");
            for (role, name, rect) in nodes {
                assert!(
                    rect.right() <= side.right() - 8.0 + TOLERANCE,
                    "{what}: {role:?}「{name}」{rect:?} は右ペイン {side:?} の中"
                );
            }
        }
    }
}

/// 「詳細」のボタンは、右ペインが最小の幅でも、見えている部分を押せる。
#[test]
fn r15_the_detail_buttons_can_be_pressed_on_their_visible_part() {
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let mut fixture = screen_fixture("r15-detail", pixels_per_point);
        fixture.load_and_select("a.wav", 48000, 480_000);
        fixture.install_analysis(vec![note_a(), note_b()], None);
        fixture.show_detail();
        fixture.narrow_side_pane();
        fixture.select_notes_of(0, &[1, 2]);
        fixture.harness.run();
        for label in [APPLY_SELECTED, CLEAR_SELECTED] {
            let side = must(fixture.app().layout().side_pane, "side_pane");
            let button = must_part(fixture.side_part(Role::Button, label)).0;
            let visible = button.intersect(side);
            assert!(visible.is_positive(), "{what}: 「{label}」が見える");
            let history = fixture.history();
            fixture.click_at(visible.center());
            fixture.harness.run_steps(3);
            assert_eq!(fixture.history(), history + 1, "{what}: 「{label}」が効く");
        }
    }
}

/// `キー` の行と `合わせる単位` の行は、文字の横に選択が入らないとき、選択を次の行に置く。
#[test]
fn r15_the_selections_move_to_the_next_line_when_they_do_not_fit_beside_their_names() {
    for pixels_per_point in SCALES {
        for name in ["キー", "合わせる単位"] {
            let what = format!("表示倍率 {pixels_per_point} の「{name}」の行");
            let mut harness = guide_screen(pixels_per_point, 480.0, GuideScene::default());
            let rects = |harness: &Harness<'_, GuideScreen>| {
                (
                    harness.get_by_role_and_label(Role::Label, name).rect(),
                    harness.get_by_role_and_label(Role::ComboBox, name).rect(),
                )
            };
            let (_, combo) = rects(&harness);
            // 左端から選択の右端まで、右の余白 8 px
            let exact = combo.right() + 8.0;
            set_guide_width(&mut harness, exact + 1.0);
            let (label, combo) = rects(&harness);
            assert!(
                label.right() <= combo.left() && label.center().y < combo.bottom(),
                "{what}: 入るときは横 {label:?} {combo:?}"
            );
            set_guide_width(&mut harness, exact - 2.0);
            let (label, combo) = rects(&harness);
            assert!(
                combo.top() >= label.bottom()
                    && combo.right() <= exact - 2.0 - 8.0 + PIXEL_ROUNDING,
                "{what}: 入らないときは次の行 {label:?} {combo:?}"
            );
        }
    }
}
