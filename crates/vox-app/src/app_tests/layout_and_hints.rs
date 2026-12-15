//! 上段と下段の初期の高さ・ボタンの余白・揺れの説明のテスト (feature doc f076 の L1・L2・B1・B2・T1・T2)。
//!
//! 期待値は feature doc の literal。 ウィンドウの大きさは `Fixture` の既定 (表示の高さ 400 px になる大きさ)。

use super::guide::must_part;
use super::*;

/// 起動直後に決まる、下段の高さ (px。 タブの見出しを含む)。 最初の描画の左の列の高さ (705 px。 800 px の
/// ウィンドウからメニュー・ツールバー・ステータス表示の行を除いたもの) の 0.6 倍。
const STARTUP_LOWER_HEIGHT: f64 = 423.0;
/// 表示の高さ 400 px の上段の高さ (px)。 時間ルーラー 24 px + 表示の高さ 400 px + 横スクロールバー 16 px。
const STARTUP_UPPER_HEIGHT: f64 = 440.0;

// ---- L1: 起動時の高さ ----

#[test]
fn l1_the_lower_pane_starts_at_six_tenths_of_the_column() {
    let fixture = Fixture::new("f076-l1");
    let lower = must(fixture.app().layout().lower, "lower");
    let upper = must(fixture.app().layout().upper, "upper");
    let area = must(
        fixture.app().layout().vocal_editor_area,
        "vocal_editor_area",
    );
    assert_close(
        f64::from(lower.height()),
        STARTUP_LOWER_HEIGHT,
        "下段の高さ",
    );
    assert_close(
        f64::from(upper.height()),
        STARTUP_UPPER_HEIGHT,
        "上段の高さ",
    );
    // 音符の領域は、下段 423 px から見出しの行 (28 px) と声の大きさのグラフの欄 (57 px) を除いた 338 px
    assert_close(f64::from(area.height()), 338.0, "音符の領域の高さ");
}

// ---- L2: 決めた高さは保つ ----

#[test]
fn l2_a_dragged_height_survives_new_and_open_and_is_not_saved() {
    let mut fixture = Fixture::new("f076-l2");
    fixture.load_wav("a.wav", 44100, 100);
    let handle = must(fixture.app().layout().lower_handle, "lower_handle").center();
    fixture.drag(handle, handle - vec2(0.0, 50.0));
    // 起動時の 423 px から、上へ 50 px
    let lower_height =
        |fixture: &Fixture| f64::from(must(fixture.app().layout().lower, "lower").height());
    assert_close(lower_height(&fixture), 473.0, "ドラッグのあと");
    let song = fixture.save_as("f076-l2");
    let json = std::fs::read_to_string(song.join("project.json")).unwrap();
    assert!(!json.contains("lower_height"), "高さは保存しない");
    fixture.file_item("新規プロジェクト");
    assert_close(lower_height(&fixture), 473.0, "新規のあと");
    fixture.open_dir(&song);
    assert_close(lower_height(&fixture), 473.0, "開いたあと");
}

// ---- B1・B2: ボタンの余白 ----

/// ボタンの文字 (`TextStyle::Button`) の大きさ。 ボタンの矩形の期待値を、文字の大きさから求めるために使う。
fn button_text_size(ctx: &egui::Context, label: &str) -> egui::Vec2 {
    let font = egui::TextStyle::Button.resolve(&ctx.global_style());
    ctx.fonts_mut(|fonts| fonts.layout_no_wrap(label.to_string(), font, Color32::WHITE))
        .size()
}

/// ボタンの矩形が、文字の大きさに 横 14 px ずつ・縦 6 px ずつの余白を足した大きさ (縦は `interact_size.y` = 18 px 以上) になる。
fn assert_roomy(rect: egui::Rect, text: egui::Vec2, what: &str) {
    assert_close(
        f64::from(rect.width()),
        f64::from(text.x) + 28.0,
        &format!("{what} の幅 (文字 + 28)"),
    );
    assert_close(
        f64::from(rect.height()),
        (f64::from(text.y) + 12.0).max(18.0),
        &format!("{what} の高さ (文字 + 12)"),
    );
}

/// 部品 `show` だけを描く画面を作り、役割がボタンで名前が `label` のものの矩形と、文字の大きさを返す。
fn button_in_scene(
    mut show: impl FnMut(&egui::Context) + 'static,
    label: &str,
) -> (egui::Rect, egui::Vec2) {
    let mut harness = Harness::builder()
        .with_size(vec2(800.0, 600.0))
        .allow_missing_glyphs()
        .build_ui(move |ui| show(ui.ctx()));
    harness.run();
    let rect = harness
        .get_by_role_and_label(egui::accesskit::Role::Button, label)
        .rect();
    (rect, button_text_size(&harness.ctx, label))
}

#[test]
fn b1_guide_buttons_use_the_roomy_padding() {
    use egui::accesskit::Role;
    let mut fixture = Fixture::new("f076-b1-guide");
    let ctx = fixture.harness.ctx.clone();
    // 歌ってみたボーカルがない: ①-1 の `読み込む…`、①-2 の `読み込む…`、①-3 の 5 つのボタン
    for (step, label) in [
        (0, "読み込む…"),
        (1, "読み込む…"),
        (2, "補正する"),
        (2, "補正を取り消す"),
        (2, "弱い"),
        (2, "ふつう"),
        (2, "強い"),
    ] {
        let rect = must_part(fixture.guide_step_part(step, Role::Button, label)).0;
        assert_roomy(
            rect,
            button_text_size(&ctx, label),
            &format!("①-{} の {label}", step + 1),
        );
    }
    // 歌ってみたボーカルがある: ①-1 の `＋ 追加`
    let path = fixture.tmp.write("vocal.wav", &guide::two_note_wav());
    fixture.load(&path);
    let rect = must_part(fixture.guide_step_part(0, Role::Button, "＋ 追加")).0;
    assert_roomy(rect, button_text_size(&ctx, "＋ 追加"), "①-1 の ＋ 追加");
}

#[test]
fn b1_dialog_buttons_use_the_roomy_padding() {
    use crate::confirm_dialog;
    use crate::error_window::ErrorWindow;
    use crate::recovery_dialog;

    for label in ["保存する", "保存しない", "キャンセル"] {
        let (rect, text) = button_in_scene(
            |ctx| {
                confirm_dialog::unsaved_changes(ctx);
            },
            label,
        );
        assert_roomy(rect, text, &format!("保存の確認の {label}"));
    }
    for label in ["上書きする", "キャンセル"] {
        let (rect, text) = button_in_scene(
            |ctx| {
                confirm_dialog::overwrite(ctx, std::path::Path::new("song.voxproj"));
            },
            label,
        );
        assert_roomy(rect, text, &format!("上書きの確認の {label}"));
    }
    for label in ["復旧する", "破棄する"] {
        let leftover = vox_core::LeftoverSession {
            folder: PathBuf::new(),
            saved_at: 0,
            project_path: None,
        };
        let (rect, text) = button_in_scene(
            move |ctx| {
                recovery_dialog::show(ctx, &leftover, 0);
            },
            label,
        );
        assert_roomy(rect, text, &format!("復旧の提案の {label}"));
    }
    let mut window = ErrorWindow::default();
    window.push("読み込めませんでした".to_string());
    let (rect, text) = button_in_scene(move |ctx| window.show(ctx, false), "閉じる");
    assert_roomy(rect, text, "エラーの表示の 閉じる");
}

#[test]
fn b2_other_widgets_keep_the_default_padding() {
    use egui::accesskit::Role;
    let mut fixture = Fixture::new("f076-b2");
    let ctx = fixture.harness.ctx.clone();

    // ガイドの手順の題 (段階の見出しのボタン。 枠なしで、高さは 32 px): 幅は文字だけ
    let heading = "▾ ① 基本補正";
    let rect = fixture.button_rect(heading);
    assert_close(
        f64::from(rect.width()),
        f64::from(button_text_size(&ctx, heading).x),
        "見出しの幅 (文字だけ)",
    );
    assert_close(f64::from(rect.height()), 32.0, "見出しの高さ");

    // ①-3 のキーの選択は、ツールバーのキーの選択と同じ大きさ
    let guide_key = must(
        fixture.guide_key_node().map(|node| node.rect()),
        "guide key select",
    );
    let toolbar_key = fixture
        .toolbar_key_node()
        .map_or(egui::Rect::NOTHING, |node| node.rect());
    assert_close(
        f64::from(guide_key.width()),
        f64::from(toolbar_key.width()),
        "キーの選択の幅",
    );
    assert_close(
        f64::from(guide_key.height()),
        f64::from(toolbar_key.height()),
        "キーの選択の高さ",
    );

    // ツールバーの再生のボタンは 28 × 24 px
    let play = fixture.button_rect("再生");
    assert_close(f64::from(play.width()), 28.0, "再生のボタンの幅");
    assert_close(f64::from(play.height()), 24.0, "再生のボタンの高さ");

    // 「詳細」のチェックボックス: 幅は 印 (14 px) + 印と文字の間 (4 px) + 文字 (横の余白は足さない)、高さは 20 px
    fixture.show_detail();
    let snap = must(
        fixture
            .query_part(Role::CheckBox, "半音に合わせる")
            .map(|node| node.rect()),
        "snap checkbox",
    );
    let text = button_text_size(&ctx, "半音に合わせる");
    assert_close(
        f64::from(snap.width()),
        f64::from(text.x) + 14.0 + 4.0,
        "チェックボックスの幅",
    );
    assert_close(f64::from(snap.height()), 20.0, "チェックボックスの高さ");
}
