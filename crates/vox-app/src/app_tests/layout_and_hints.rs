//! 上段と下段の初期の高さ・ボタンの余白・揺れの説明のテスト (feature doc f076 の L1・L2・B1・B2・T1・T2)。
//!
//! 期待値は feature doc の literal。 ウィンドウの大きさは `Fixture` の既定 (表示の高さ 400 px になる大きさ)。

use super::guide::must_part;
use super::*;

/// `Fixture` の準備が与える下段の高さ (px。 タブの見出しを含む)。 直す前の書体で、メニューバーを 28 px にする前の
/// 最初の描画の左の列の高さ (705 px。 800 px のウィンドウからメニュー・ツールバー・ステータス表示の行を除いたもの) の
/// 0.6 倍。
const PREPARED_LOWER: f64 = 423.0;
/// 表示の高さ 400 px の上段の高さ (px)。 時間ルーラー 40 px + 表示の高さ 400 px + 横スクロールバー 16 px。
const STARTUP_UPPER_HEIGHT: f64 = 456.0;

// ---- L1: 起動時の高さ ----

/// 最初の描画のステータス表示の高さ (px)。 名前の行だけで、パネルの最小の高さになるため、書体によらない。
const FIRST_STATUS_HEIGHT: f32 = 25.0;

/// 起動して落ち着いた時点 (大きさを合わせ直す前) の (上段, 下段) の高さを、ツールバーとステータス表示の位置から求める。
/// 上段の元の高さは、最初の描画の列の 4 割。 次の描画でステータス表示の行が増えて列が低くなっても決め直さず、下段が
/// 受ける。 ツールバーとステータス表示の行の高さは、書体で変わる。
fn expected_startup_pane_heights(fixture: &Fixture) -> (f32, f32) {
    let layout = fixture.app().layout();
    let toolbar_bottom = must(layout.toolbar, "toolbar").bottom();
    let status = must(layout.status, "status");
    let upper = (status.bottom() - toolbar_bottom - FIRST_STATUS_HEIGHT) * 4.0 / 10.0;
    (upper, status.top() - toolbar_bottom - upper)
}

#[test]
fn l1_the_lower_pane_starts_at_six_tenths_of_the_column() {
    let fixture = Fixture::new("f076-l1");
    let launched = Fixture::launch(
        "f076-l1-launched",
        INITIAL_SIZE,
        |_, _| {},
        |_, _| {},
        |app| app,
        None,
    );
    assert_pane_heights(
        fixture.startup_pane_heights,
        expected_startup_pane_heights(&launched),
    );
    // 直す前の書体 (egui の標準の書体だけ。 行の高さは同じ) では、同じ式が最初の列 689 px の 275.6 px と 399.4 px になる
    let definitions = fonts::font_definitions(fonts::SystemFonts {
        latin: None,
        japanese: None,
        symbol: None,
    });
    let builder = Harness::builder()
        .with_context_setup(move |ctx| ctx.set_fonts(definitions))
        .allow_missing_glyphs();
    let old = Fixture::launch_built(
        "f076-l1-old",
        builder,
        INITIAL_SIZE,
        |_, _| {},
        |_, _| {},
        |app| app,
        None,
    );
    assert_pane_heights(expected_startup_pane_heights(&old), (275.6, 399.4));
    let upper = must(old.app().layout().upper, "upper");
    let lower = must(old.app().layout().lower, "lower");
    assert_pane_heights((upper.height(), lower.height()), (275.6, 399.4));
    let lower = must(fixture.app().layout().lower, "lower");
    let upper = must(fixture.app().layout().upper, "upper");
    let area = must(
        fixture.app().layout().vocal_editor_area,
        "vocal_editor_area",
    );
    assert_close(f64::from(lower.height()), PREPARED_LOWER, "下段の高さ");
    assert_close(
        f64::from(upper.height()),
        STARTUP_UPPER_HEIGHT,
        "上段の高さ",
    );
    // 音符の領域は、下段 423 px から見出しの行 (28 px) と声の大きさのグラフの欄 (57 px) を除いた 338 px
    assert_close(f64::from(area.height()), 338.0, "音符の領域の高さ");
}

/// 上段と下段の高さが一致することを確かめる (浮動小数点の丸めの分だけ許す)。
fn assert_pane_heights(actual: (f32, f32), expected: (f32, f32)) {
    assert_close(f64::from(actual.0), f64::from(expected.0), "上段の元の高さ");
    assert_close(f64::from(actual.1), f64::from(expected.1), "下段の高さ");
}

// ---- L2: 決めた高さは保つ ----

#[test]
fn l2_a_dragged_height_survives_new_and_open_and_is_not_saved() {
    // 保つのは上段の元の高さ。 下段は、左の列の高さ (ステータス表示の行数で変わる) から上段を引いた残り
    let mut fixture = Fixture::new("f076-l2");
    fixture.load_wav("a.wav", 44100, 100);
    let handle = must(fixture.app().layout().lower_handle, "lower_handle").center();
    fixture.drag(handle, handle - vec2(0.0, 50.0));
    // 起動時の上段 456 px から、上へ 50 px
    let upper_height =
        |fixture: &Fixture| f64::from(must(fixture.app().layout().upper, "upper").height());
    assert_close(upper_height(&fixture), 406.0, "ドラッグのあと");
    let song = fixture.save_as("f076-l2");
    let json = std::fs::read_to_string(song.join("project.json")).unwrap();
    for key in ["lower_height", "upper_height"] {
        assert!(!json.contains(key), "高さは保存しない: {key}");
    }
    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_close(upper_height(&fixture), 406.0, "新規のあと");
    fixture.open_dir(&song);
    assert_close(upper_height(&fixture), 406.0, "開いたあと");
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
    // 歌ってみたボーカルがある: ①-2 の `＋ 追加`
    let path = fixture.tmp.write("vocal.wav", &guide::two_note_wav());
    fixture.load(&path);
    let rect = must_part(fixture.guide_step_part(1, Role::Button, "＋ 追加")).0;
    assert_roomy(rect, button_text_size(&ctx, "＋ 追加"), "①-2 の ＋ 追加");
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

    // 次の 3 つ (見出し・再生のボタン・チェックボックス) は `button_padding` を使わないので、余白が変わっても
    // 値は動かない。 余白の変化は、あとの (a)・(b) と、インスペクターの 1 つ (別のテスト) で検出する

    // ガイドの手順の題 (段階の見出しのボタン。 枠なしで、高さは 32 px): 幅は文字だけ
    let heading = "▾ ① 基本補正";
    let rect = fixture.button_rect(heading);
    assert_close(
        f64::from(rect.width()),
        f64::from(button_text_size(&ctx, heading).x),
        "見出しの幅 (文字だけ)",
    );
    assert_close(f64::from(rect.height()), 32.0, "見出しの高さ");

    // (b) ツールバーのキーの選択の幅 = `推定` を付けた最も長い名前の幅 + 矢印 (`icon_width`) + 矢印との間 (`icon_spacing`) + 2 × 12 (ツールバーの部品の余白の横)
    let widest = std::iter::once("キーなし")
        .chain(vox_core::MusicalKey::ALL.iter().map(|key| key.name()))
        .map(|name| f64::from(button_text_size(&ctx, &format!("{name} 推定")).x))
        .fold(0.0_f64, f64::max);
    let spacing = ctx.global_style().spacing.clone();
    let toolbar_key = fixture
        .toolbar_key_node()
        .map_or(egui::Rect::NOTHING, |node| node.rect());
    assert_close(
        f64::from(toolbar_key.width()),
        widest + f64::from(spacing.icon_width) + f64::from(spacing.icon_spacing) + 2.0 * 12.0,
        "ツールバーのキーの選択の幅",
    );
    // ①-3 のキーの選択は、ツールバーのキーの選択と同じ大きさ
    let guide_key = must(
        fixture.guide_key_node().map(|node| node.rect()),
        "guide key select",
    );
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

    // ツールバーの再生のボタンは 32 × 32 px
    let play = fixture.button_rect("再生");
    assert_close(f64::from(play.width()), 32.0, "再生のボタンの幅");
    assert_close(f64::from(play.height()), 32.0, "再生のボタンの高さ");

    // 「詳細」のチェックボックス: 幅は 印 (16 px) + 印と文字の間 (8 px) + 文字 (横の余白は足さない)、高さは 24 px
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
        f64::from(text.x) + 16.0 + 8.0,
        "チェックボックスの幅",
    );
    assert_close(f64::from(snap.height()), 24.0, "チェックボックスの高さ");
}

/// (a) 「詳細」の枠ありの既定のボタン (`選択中の音符を補正`): 幅 = 文字 + 2 × 8、高さ = max(文字 + 2 × 2, `interact_size.y`)。
#[test]
fn b2_the_detail_button_keeps_the_default_padding() {
    let mut fixture = Fixture::new("f076-b2-detail");
    let ctx = fixture.harness.ctx.clone();
    fixture.show_detail();
    let rect = fixture.button_rect("選択中の音符を補正");
    let text = button_text_size(&ctx, "選択中の音符を補正");
    assert_default_padding(&ctx, rect, text, "選択中の音符を補正");
}

/// ボタンの矩形が、文字の大きさに egui の既定の余白 (横 8 px ずつ・縦 2 px ずつ) を足した大きさ (縦は `interact_size.y` 以上) になる。
fn assert_default_padding(ctx: &egui::Context, rect: egui::Rect, text: egui::Vec2, what: &str) {
    assert_close(
        f64::from(rect.width()),
        f64::from(text.x) + 16.0,
        &format!("{what} の幅 (文字 + 16)"),
    );
    assert_close(
        f64::from(rect.height()),
        (f64::from(text.y) + 4.0).max(f64::from(ctx.global_style().spacing.interact_size.y)),
        &format!("{what} の高さ (文字 + 4)"),
    );
}

#[test]
fn b2_the_inspector_button_keeps_the_default_padding() {
    // 参照切れのトラックだけに出る `再リンク` (インスペクターの枠ありのボタン)
    let (mut fixture, _a, _project) = super::project::s14("f076-b2-inspector", None);
    fixture.show_detail();
    fixture.click_row(0);
    let ctx = fixture.harness.ctx.clone();
    let rect = fixture.button_rect("再リンク");
    assert_default_padding(&ctx, rect, button_text_size(&ctx, "再リンク"), "再リンク");
}

// ---- T1・T2: 揺れとふらつきの説明 ----

pub(super) const MODULATION_HINT: &str =
    "ビブラートなどの速い音の高さの動きの量です。100% で元のまま、0% で動きがなくなります。";
pub(super) const DRIFT_HINT: &str =
    "音符の中でゆっくり上下する音の高さのずれの量です。100% で元のまま、0% でずれがなくなります。";

impl Fixture {
    /// ポインターを `pos` に置き、ツールチップの遅れ (egui の既定 0.5 秒) より十分長く描画を進める。
    pub(super) fn hover_and_wait(&mut self, pos: Pos2) {
        self.harness.hover_at(pos);
        for _ in 0..30 {
            self.harness.step();
        }
    }

    /// いま描いている文のうち、説明の 2 文のどれかに一致するもの。
    fn shown_hints(&self) -> Vec<String> {
        self.painted_texts()
            .into_iter()
            .filter(|text| text == MODULATION_HINT || text == DRIFT_HINT)
            .collect()
    }

    /// いま描いている文のうち、位置 `pos` を含むもの (なければ `None`)。
    fn painted_text_at(&self, pos: Pos2) -> Option<String> {
        self.shapes().into_iter().find_map(|shape| match shape {
            Shape::Text(text) if text.visual_bounding_rect().contains(pos) => {
                Some(text.galley.text().to_string())
            }
            _ => None,
        })
    }

    /// 「詳細」の `label` (「揺れ」か「ふらつき」) の名前のラベルの中心。
    fn detail_label_center(&self, label: &str) -> Pos2 {
        let mut nodes = self
            .harness
            .query_all_by_role_and_label(egui::accesskit::Role::Label, label);
        let first = nodes.next();
        assert!(nodes.next().is_none(), "ラベル「{label}」が 2 つ以上ある");
        must(first.map(|node| node.rect()), label).center()
    }
}

#[test]
fn t1_detail_labels_show_the_hints_with_and_without_a_selection() {
    for (selected, name) in [(false, "disabled"), (true, "enabled")] {
        for (label, hint, other) in [
            ("揺れ", MODULATION_HINT, DRIFT_HINT),
            ("ふらつき", DRIFT_HINT, MODULATION_HINT),
        ] {
            let mut fixture = Fixture::scale_fixture(&format!("f076-t1-{name}"), &[]);
            if selected {
                fixture.select_notes_for_scale(&[1], Some(1));
            }
            // 境界: ポインターを置く前は出ない
            assert_eq!(
                fixture.shown_hints(),
                Vec::<String>::new(),
                "{name} {label} 置く前"
            );
            let center = fixture.detail_label_center(label);
            fixture.hover_and_wait(center);
            let shown = fixture.shown_hints();
            assert!(
                shown.contains(&hint.to_string()),
                "{name} {label}: {shown:?}"
            );
            assert!(
                !shown.contains(&other.to_string()),
                "{name} {label}: {shown:?}"
            );
        }
    }
}

#[test]
fn t2_guide_label_and_slider_parts_show_no_hint() {
    // ガイドの ①-4 の「揺れ」のラベル。 説明が出ないことを、同じ手順で「詳細」のラベルに出ることと並べて確かめる
    let mut guide = Fixture::new("f076-t2-guide");
    let label = guide
        .guide_nodes()
        .into_iter()
        .find(|(role, text, _, _)| *role == egui::accesskit::Role::Label && text == "揺れ")
        .map(|(_, _, _, rect)| rect);
    guide.hover_and_wait(must(label, "ガイドの揺れのラベル").center());
    assert_eq!(
        guide.shown_hints(),
        Vec::<String>::new(),
        "ガイドの揺れのラベル"
    );

    // 「詳細」のスライダーとパーセントの欄の上 (有効・無効の両方)
    for (selected, name) in [(false, "disabled"), (true, "enabled")] {
        let mut fixture = Fixture::scale_fixture(&format!("f076-t2-{name}"), &[]);
        if selected {
            fixture.select_notes_for_scale(&[1], Some(1));
        }
        let slider = must(
            fixture
                .app()
                .layout()
                .modulation_slider
                .map(|slider| slider.rect),
            "slider",
        );
        // スライダーの中央と、値の列 (スライダーの右 6 px の間隔のあと) の文字の上
        let percent_pos = Pos2::new(slider.right() + 6.0 + 10.0, slider.center().y);
        // 位置の仮定が外れたら (パーセントの文字がそこにないなら) ここで落ちる
        assert_eq!(
            fixture.painted_text_at(percent_pos).as_deref(),
            Some("100%"),
            "{name}: パーセントの欄の位置にある文字"
        );
        for (pos, what) in [
            (slider.center(), "スライダー"),
            (percent_pos, "パーセントの欄"),
        ] {
            fixture.hover_and_wait(pos);
            assert_eq!(fixture.shown_hints(), Vec::<String>::new(), "{name} {what}");
        }
        // 音符を選んだ状態 (①-4 が有効) のガイドの「揺れ」のラベルにも、説明は出ない
        if selected {
            fixture.show_guide();
            let label = fixture
                .guide_nodes()
                .into_iter()
                .find(|(role, text, _, _)| *role == egui::accesskit::Role::Label && text == "揺れ")
                .map(|(_, _, _, rect)| rect);
            fixture.hover_and_wait(must(label, "有効のガイドの揺れのラベル").center());
            assert_eq!(
                fixture.shown_hints(),
                Vec::<String>::new(),
                "有効のガイドの揺れのラベル"
            );
        }
    }
}
