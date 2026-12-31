//! 共通の部品 (主なボタン、チェック、ラジオ、入力欄、ツールチップ) が、画面で使われていること (feature doc f189 の
//! R2・R4・R10)。 部品の状態ごとの見た目は `widgets.rs` の単体テストで確かめる。

use egui::Rect;
use egui::accesskit::{Role, Toggled};
use egui::epaint::TextShape;
use vox_core::SnapUnit;

use super::fonts_layout::report_missing_app_fonts;
use super::layout_and_hints::{DRIFT_HINT, MODULATION_HINT};
use super::*;
use crate::auto_correction::{CorrectionStrength, TimingStrength};
use crate::availability::Availability;
use crate::confirm_dialog::{self, ManualOverwriteCounts, ManualOverwriteTarget};
use crate::error_window::ErrorWindow;
use crate::export_window::{ExportView, ExportWindow};
use crate::guide::{self, CoverVocalStep, ExportStep, GuideStage, KaraokeStep};
use crate::note_section::ScaleView;
use crate::test_shapes::{near, painted_shapes};
use crate::{job_row, menu_items, recovery_dialog, theme};

const ORANGE: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
/// 強調の色のどれか (通常、ホバー、押下、無効)。
const ORANGES: [Color32; 4] = [
    ORANGE,
    Color32::from_rgb(0xFF, 0xB2, 0x6A),
    Color32::from_rgb(0xE0, 0x86, 0x30),
    Color32::from_rgba_premultiplied(128, 80, 35, 128),
];
/// 主なボタンでないボタンの、通常の背景。
const PLAIN: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
/// オフの印の色。
const OFF: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);

// ---- 共通 ----

/// アプリと同じ書体と配色で、`show` だけを描く画面。
pub(super) fn scene(mut show: impl FnMut(&mut egui::Ui) + 'static) -> Harness<'static, ()> {
    let builder = with_app_fonts(Harness::builder().with_size(vec2(600.0, 1200.0)));
    let mut harness = builder.build_ui(move |ui| show(ui));
    theme::apply(&harness.ctx);
    harness.run();
    // 大きさを切り替えた後の描画で、ウィンドウの位置が落ち着くまで進める
    harness.run_steps(2);
    harness
}

/// `rect` に描いた四角の、透明でない塗り。
fn fills_in(shapes: &[Shape], rect: Rect) -> Vec<Color32> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if near(shape.rect, rect) && shape.fill.a() > 0 => Some(shape.fill),
            _ => None,
        })
        .collect()
}

/// 名前が `label` のボタンすべて (1 つ以上) の背景が `expected` だけであること。
#[track_caller]
pub(super) fn assert_button_fill<State>(
    harness: &Harness<'_, State>,
    label: &str,
    expected: Color32,
) {
    let rects: Vec<Rect> = harness
        .query_all_by_role_and_label(Role::Button, label)
        .map(|node| node.rect())
        .collect();
    assert!(!rects.is_empty(), "「{label}」のボタンがある");
    let shapes = painted_shapes(harness);
    for rect in rects {
        assert_eq!(fills_in(&shapes, rect), [expected], "「{label}」の背景");
    }
}

/// 名前が `label` のボタンが橙の塗りを持たないこと。
#[track_caller]
fn assert_not_orange<State>(harness: &Harness<'_, State>, label: &str) {
    assert_button_fill(harness, label, PLAIN);
}

/// ④-1 の結果があるガイドで、`stage` を開いた画面。
fn guide_scene(stage: GuideStage, cover: CoverVocalStep, width: f32) -> Harness<'static, ()> {
    let mut stage = stage;
    let (mut snap, mut beat) = (true, false);
    let mut unit = SnapUnit::default();
    let mut strength = CorrectionStrength::default();
    let mut timing_strength = TimingStrength::default();
    let scale = ScaleView {
        availability: crate::availability::Availability::when(false, || None),
        modulation_percent: 100,
        drift_percent: 100,
    };
    scene(move |ui| {
        let rect = Rect::from_min_size(ui.max_rect().min, vec2(width, ui.max_rect().height()));
        guide::show(
            ui,
            rect,
            &mut stage,
            guide::GuideView {
                cover,
                karaoke: KaraokeStep::NoKaraoke,
                karaoke_analysis: crate::availability::Availability::ENABLED,
                notes_analysis: crate::availability::Availability::ENABLED,
                alignment: Default::default(),
                alignment_availability: crate::availability::Availability::ENABLED,
                correction_done: false,
                load_enabled: true,
                snap_to_semitone: &mut snap,
                snap_to_beat: &mut beat,
                snap_unit: &mut unit,
                scale: &scale,
                export: ExportStep {
                    percent: None,
                    result: Some("結果".to_string()),
                    enabled: true,
                },
                original: Default::default(),
                correction: guide::CorrectionView {
                    strength: &mut strength,
                    timing_strength: &mut timing_strength,
                    apply: crate::availability::Availability::ENABLED,
                    clear: crate::availability::Availability::ENABLED,
                    result: None,
                    notices: Vec::new(),
                },
            },
        );
    })
}

/// 書き出しの設定画面だけの画面。
fn export_scene(refusal: &[&str]) -> Harness<'static, ()> {
    let mut window = ExportWindow::default();
    let view = ExportView {
        selection: None,
        loop_range: None,
        match_rate: None,
        analyzing: Vec::new(),
        original_audible: false,
        refusal: refusal.iter().map(|text| text.to_string()).collect(),
        enabled: true,
    };
    let mut opened = false;
    scene(move |ui| {
        if !opened {
            window.open(ui.ctx());
            opened = true;
        }
        window.show(ui.ctx(), &view);
    })
}

/// 手で直した値の上書きの確認だけの画面。
fn manual_overwrite_scene(selected: usize) -> Harness<'static, ()> {
    let mut target = if selected == 0 {
        ManualOverwriteTarget::SelectedNotes
    } else {
        ManualOverwriteTarget::AllNotes
    };
    scene(move |ui| {
        let counts = ManualOverwriteCounts { all: 3, selected };
        confirm_dialog::manual_overwrite(ui.ctx(), &mut target, counts, false);
    })
}

// ---- R4: 橙のボタン ----

#[test]
fn r4_only_the_seven_buttons_and_play_are_orange() {
    let path = std::path::Path::new("song.voxproj");

    // 確認のダイアログの 4 つ。 元に戻せない「上書きする」は橙にしない (f200)
    let harness = scene(|ui| {
        confirm_dialog::unsaved_changes(ui.ctx(), "変更を保存しますか?");
    });
    assert_button_fill(&harness, "保存する", ORANGE);
    assert_not_orange(&harness, "保存しない");
    assert_not_orange(&harness, "キャンセル");

    let harness = scene(move |ui| {
        confirm_dialog::overwrite(ui.ctx(), path);
    });
    assert_not_orange(&harness, "上書きする");
    assert_not_orange(&harness, "キャンセル");

    let harness = scene(|ui| {
        confirm_dialog::overwrite_export(ui.ctx(), std::path::Path::new("mix.wav"));
    });
    assert_not_orange(&harness, "上書きする");
    assert_not_orange(&harness, "キャンセル");

    let harness = scene(move |ui| {
        confirm_dialog::missing_recent_project(ui.ctx(), path);
    });
    assert_button_fill(&harness, "一覧から消す", ORANGE);
    assert_not_orange(&harness, "残す");

    let harness = manual_overwrite_scene(1);
    assert_button_fill(&harness, "消して補正する", ORANGE);
    assert_not_orange(&harness, "キャンセル");
    // 押せないときは、薄い橙
    let harness = manual_overwrite_scene(0);
    assert_button_fill(&harness, "消して補正する", ORANGES[3]);

    let leftover = vox_core::LeftoverSession {
        folder: PathBuf::new(),
        saved_at: 0,
        project_path: None,
    };
    let harness = scene(move |ui| {
        recovery_dialog::show(ui.ctx(), &leftover, 0);
    });
    assert_button_fill(&harness, "復旧する", ORANGE);
    assert_not_orange(&harness, "破棄する");

    // ガイドの 2 つ
    let harness = guide_scene(GuideStage::Basic, CoverVocalStep::NoVocal, 400.0);
    assert_button_fill(&harness, "補正する", ORANGE);
    assert_not_orange(&harness, "補正を取り消す");
    assert_not_orange(&harness, "読み込む…");
    let harness = guide_scene(GuideStage::Export, CoverVocalStep::NoVocal, 400.0);
    assert_button_fill(&harness, "MIX 音源を書き出す…", ORANGE);
    assert_not_orange(&harness, "フォルダを開く");

    // 書き出しの画面の 1 つ
    let harness = export_scene(&[]);
    assert_button_fill(&harness, "書き出す…", ORANGE);
    assert_not_orange(&harness, "閉じる");
    let harness = export_scene(&["書き出せません"]);
    assert_button_fill(&harness, "書き出す…", ORANGES[3]);

    // 「エラー」の「閉じる」は橙にしない
    let mut window = ErrorWindow::default();
    window.push("読み込めませんでした".to_string());
    let harness = scene(move |ui| window.show(ui.ctx(), false));
    assert_not_orange(&harness, "閉じる");

    // ツールバーの再生
    let mut fixture = Fixture::new("rhea-orange");
    fixture.harness.run_steps(3);
    let shapes = fixture.shapes();
    let play = fixture.part(Role::Button, "再生").rect();
    assert!(
        shapes.iter().any(|shape| matches!(shape,
            Shape::Rect(shape) if near(shape.rect, play) && shape.fill == ORANGE)),
        "再生のボタンは橙"
    );
    for name in ["停止", "先頭へ"] {
        let rect = fixture.part(Role::Button, name).rect();
        assert!(
            fills_in(&shapes, rect)
                .iter()
                .all(|fill| !ORANGES.contains(fill)),
            "「{name}」は橙でない"
        );
    }
}

// ---- R2: チェックとラジオ ----

/// 画面にあるすべてのチェックボックスとラジオボタンが、行の高さ 24 px で、16x16 の印を状態の色で塗ること。
/// 調べた部品の名前を返す。
#[track_caller]
fn assert_marks<State>(harness: &Harness<'_, State>, what: &str) -> Vec<String> {
    let shapes = painted_shapes(harness);
    let mut checked = Vec::new();
    for role in [Role::CheckBox, Role::RadioButton] {
        for node in harness.query_all_by_role(role) {
            let access = node.accesskit_node();
            let name = access.label().unwrap_or_default();
            let what = format!("{what} の「{name}」");
            let row = node.rect();
            assert_eq!(row.height(), 24.0, "{what} の行の高さ");
            let mark = Rect::from_min_size(
                Pos2::new(row.left(), row.center().y - 8.0),
                vec2(16.0, 16.0),
            );
            let on = access.toggled() == Some(Toggled::True);
            let mut expected = if on { ORANGE } else { OFF };
            if access.is_disabled() {
                expected = if on {
                    ORANGES[3]
                } else {
                    Color32::from_rgba_premultiplied(29, 32, 40, 128)
                };
            }
            if role == Role::CheckBox {
                assert_eq!(fills_in(&shapes, mark), [expected], "{what} の印");
            } else {
                let fills: Vec<Color32> = shapes
                    .iter()
                    .filter_map(|shape| match shape {
                        Shape::Circle(circle)
                            if (circle.center - mark.center()).length() < 0.1
                                && circle.radius == 8.0
                                && circle.fill.a() > 0 =>
                        {
                            Some(circle.fill)
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(fills, [expected], "{what} の印");
            }
            checked.push(name);
        }
    }
    checked
}

#[track_caller]
fn assert_includes(names: &[String], wanted: &[&str]) {
    for name in wanted {
        assert!(
            names.iter().any(|actual| actual == name),
            "「{name}」を調べた: {names:?}"
        );
    }
}

#[test]
fn r2_the_checks_and_radios_on_the_screens_are_filled_when_on() {
    let mut fixture = Fixture::new("rhea-marks");
    fixture.load_and_select("a.wav", 44100, 44100);
    fixture.show_detail();
    fixture.harness.remove_cursor();
    fixture.harness.run();
    let names = assert_marks(&fixture.harness, "「詳細」");
    assert_includes(
        &names,
        &[
            "左右で比較",
            "ミュート",
            "ソロ",
            "表示",
            "半音に合わせる",
            "拍に合わせる",
            "カーブを描く",
            "発音位置を直す",
        ],
    );

    let harness = guide_scene(GuideStage::Basic, CoverVocalStep::NoVocal, 400.0);
    assert_includes(
        &assert_marks(&harness, "ガイド"),
        &["半音に合わせる", "拍に合わせる"],
    );

    let harness = export_scene(&[]);
    assert_includes(
        &assert_marks(&harness, "書き出しの画面"),
        &["小さな音のざらつきを抑える（ディザ）"],
    );

    for selected in [0, 1] {
        let harness = manual_overwrite_scene(selected);
        assert_eq!(assert_marks(&harness, "上書きの確認").len(), 2);
    }
}

// ---- 入力欄 ----

/// 画面に文字を描いているすべての入力欄の、文字の縦の中心が欄の中心にあること。 調べた数を返す。
/// (「詳細」の下の端より下へ送られた欄は、描かないので調べない。)
#[track_caller]
fn assert_fields_centered(fixture: &Fixture, what: &str) -> usize {
    let texts: Vec<TextShape> = fixture
        .shapes()
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text),
            _ => None,
        })
        .collect();
    let mut count = 0;
    for node in fixture.harness.query_all_by_role(Role::TextInput) {
        let rect = node.rect();
        let value = node.accesskit_node().value().unwrap_or_default();
        assert_eq!(rect.height(), 32.0, "{what} の欄「{value}」の高さ");
        let inside: Vec<&TextShape> = texts
            .iter()
            .filter(|text| {
                text.galley.text() == value && rect.contains(text.visual_bounding_rect().center())
            })
            .collect();
        if inside.is_empty() {
            continue;
        }
        assert_eq!(inside.len(), 1, "{what} の欄「{value}」の文");
        let center = inside[0].pos.y + inside[0].galley.size().y / 2.0;
        assert!(
            (center - rect.center().y).abs() <= 1.0,
            "{what} の欄「{value}」: 文字の中心 {center}、欄の中心 {}",
            rect.center().y
        );
        count += 1;
    }
    count
}

#[test]
fn the_fields_on_the_screens_center_their_text() {
    let mut fixture = Fixture::new("rhea-fields");
    fixture.load_and_select("a.wav", 44100, 44100);
    fixture.set_tempo_120();
    fixture.show_detail();
    let in_detail = assert_fields_centered(&fixture, "「詳細」");
    assert!(
        in_detail >= 4,
        "名前、音量、フェードの欄を調べた: {in_detail}"
    );

    let bpm = fixture
        .harness
        .query_all_by_role(Role::Button)
        .find(|node| {
            node.accesskit_node()
                .label()
                .is_some_and(|label| label.ends_with("BPM"))
        })
        .map(|node| node.rect());
    fixture.click_at(must(bpm, "BPM のボタン").center());
    let with_tempo = assert_fields_centered(&fixture, "「テンポと拍子」");
    assert_eq!(with_tempo, in_detail + 1);

    fixture.open_menu(&["設定", "キャッシュ設定…"]);
    assert_eq!(
        assert_fields_centered(&fixture, "「キャッシュ設定」"),
        with_tempo + 1
    );
}

// ---- R10: ツールチップ ----

/// 描いた文のうち、文が `text` で文字の大きさが 12 px のものの数。
fn small_texts(shapes: &[Shape], text: &str) -> usize {
    shapes
        .iter()
        .filter(|shape| {
            matches!(shape, Shape::Text(shape)
                if shape.galley.text() == text
                    && shape.galley.job.sections[0].format.font_id.size == 12.0)
        })
        .count()
}

/// ポインターを `pos` に置いて待ち、`text` の 12 px の吹き出しが 1 つ出ること。
#[track_caller]
fn assert_tooltip<State>(harness: &mut Harness<'_, State>, pos: Pos2, text: &str) {
    harness.remove_cursor();
    harness.run_steps(30);
    assert_eq!(
        small_texts(&painted_shapes(harness), text),
        0,
        "置く前: {text}"
    );
    harness.hover_at(pos);
    for _ in 0..30 {
        harness.step();
    }
    assert_eq!(small_texts(&painted_shapes(harness), text), 1, "{text}");
}

#[test]
fn r10_the_tooltips_use_12_px() {
    report_missing_app_fonts("r10_the_tooltips_use_12_px");
    // アイコンのボタンの名前 (無効と有効)。 キーのある無効のボタンは、キーと理由を足した 2 行
    let mut fixture = Fixture::new("rhea-tips");
    for (name, tooltip) in [
        ("元に戻す", "元に戻す (Ctrl+Z)\n元に戻せる操作がありません"),
        ("先頭へ", "先頭へ"),
    ] {
        let pos = fixture.part(Role::Button, name).rect().center();
        assert_tooltip(&mut fixture.harness, pos, tooltip);
    }
    // BPM のボタン
    let bpm = fixture.part(Role::Button, "— BPM").rect().center();
    assert_tooltip(
        &mut fixture.harness,
        bpm,
        "曲の速さです。 押すと「テンポと拍子」の画面が開きます",
    );

    // 項目の説明: 揺れとふらつきのラベル (スライダーが無効と有効)
    for selected in [false, true] {
        let mut fixture = Fixture::scale_fixture("rhea-tips-scale", &[]);
        if selected {
            fixture.select_notes_for_scale(&[1], Some(1));
        }
        for (label, hint) in [("揺れ", MODULATION_HINT), ("ふらつき", DRIFT_HINT)] {
            let pos = fixture
                .harness
                .get_by_role_and_label(Role::Label, label)
                .rect()
                .center();
            assert_tooltip(&mut fixture.harness, pos, hint);
        }
        let resolution = must(
            fixture.combo_node("細かさ").map(|node| node.rect()),
            "細かさの選択",
        );
        assert_tooltip(
            &mut fixture.harness,
            resolution.center(),
            "歌を合わせる拍の細かさです。自動では、曲全体の歌い方から決めます。3 連の曲では、8分3連か16分3連を選んでください",
        );
    }

    // メニューの無効の項目の理由
    let mut harness = scene(|ui| {
        let merge = Availability::when(false, || Some("結合できない理由"));
        menu_items::item(ui, "結合", merge, None);
    });
    let item = harness
        .get_by_role_and_label(Role::Button, "結合")
        .rect()
        .center();
    assert_tooltip(&mut harness, item, "結合できない理由");

    // ステータス表示の短くしたジョブの行
    let name = "a".repeat(200);
    let full = format!("書き出しています: {name} 42%");
    let mut harness = scene({
        let name = name.clone();
        move |ui| {
            job_row::show_job_row(ui, "書き出しています", &name, 42, 300.0);
        }
    });
    let row = harness.get_by_role(Role::Label).rect().center();
    assert_tooltip(&mut harness, row, &full);

    // ガイドの、省略したラベル (手順の題)。 どの書体でも省くように、右ペインの最小の幅より狭くする
    let title = "歌ってみたボーカルを読み込む";
    let mut harness = guide_scene(
        GuideStage::Basic,
        CoverVocalStep::Analyzed { notes: 123 },
        100.0,
    );
    let label = harness
        .get_by_role_and_label(Role::Label, title)
        .rect()
        .center();
    assert_tooltip(&mut harness, label, title);
}
