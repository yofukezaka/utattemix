//! ツールバーの画面のテスト (feature doc f021 の `### ツールバーの中身`・`### 再生コントローラー`・`### 表示`・
//! `### 比較の部品`・`### 表示切替と表示設定`、検証項目 B1〜B6・B9・B12)。
//!
//! 期待値は feature doc の表の literal。 再生の状態は偽のデバイス (`FakeOutput`) のコールバックをテストが直接呼んで進める。

// 番号付きの信号の値 (例: 0.0156402587890625) をそのまま literal で書く。 f32 で正確に表せる値である
#![allow(clippy::excessive_precision)]

use egui::accesskit::{Role, Toggled};
use egui::epaint::TextShape;
use egui::{Color32, Shape};
use vox_core::{
    Command, CompareTarget, KeyMode, MusicalKey, SongKey, TempoSection, TempoSections,
    TimeSignature,
};

use super::audio::{read_left, speakers};
use super::fonts_layout::{SCALES, screen_fixture};
use super::project::{edit_project, make_project, set_value};
use super::*;
use crate::test_shapes::{corners_at, painted_shapes};
use crate::theme;
use crate::toolbar::{self, ToolbarState};

impl Fixture {
    /// 役割が `role` で名前が `name` の部品。 なければ失敗する。
    pub(super) fn part<'a>(&'a self, role: Role, name: &'a str) -> egui_kittest::Node<'a> {
        let node = self.query_part(role, name);
        assert!(node.is_some(), "{role:?}「{name}」が表示されている");
        node.expect("直前の assert で存在を確かめた")
    }

    /// 名前が `label` の部品の領域。 なければ失敗する。
    pub(super) fn label_rect(&self, label: &str) -> egui::Rect {
        let node = self.harness.query_by_label(label);
        assert!(node.is_some(), "「{label}」が表示されている");
        node.map_or(egui::Rect::NOTHING, |node| node.rect())
    }

    /// ツールバーの領域の中にある、無効でない部品 (ボタン・チェック・選択) の名前の集合。 選択は選んでいる文言を名前とする。
    fn enabled_toolbar_parts(&self) -> std::collections::BTreeSet<String> {
        let toolbar = must(self.app().layout().toolbar, "toolbar").expand(1.0);
        self.harness
            .root()
            .children_recursive()
            .filter(|node| {
                let access = node.accesskit_node();
                matches!(
                    access.role(),
                    Role::Button | Role::CheckBox | Role::ComboBox
                ) && !access.is_disabled()
                    && node.accesskit_node().bounding_box().is_some()
                    && toolbar.contains_rect(node.rect())
            })
            .map(|node| {
                let access = node.accesskit_node();
                if access.role() == Role::ComboBox {
                    access.value().unwrap_or_default()
                } else {
                    access.label().unwrap_or_default()
                }
            })
            .collect()
    }

    /// 役割がラベルで文言が `text` のノードの数。 (名前の文字を画面に描いていないことの確認に使う。)
    fn painted_label_count(&self, text: &str) -> usize {
        self.harness
            .root()
            .children_recursive()
            .filter(|node| {
                let access = node.accesskit_node();
                access.role() == Role::Label && access.value().as_deref() == Some(text)
            })
            .count()
    }

    /// 役割が選択 (コンボボックス) で、選んでいる文言が `text` のノード。
    fn combo_with_value(&self, text: &str) -> Option<egui_kittest::Node<'_>> {
        self.harness.root().children_recursive().find(|node| {
            let access = node.accesskit_node();
            access.role() == Role::ComboBox && access.value().as_deref() == Some(text)
        })
    }

    /// 偽のデバイスで起動し、番号付きの信号のカラオケ音源を 1 つ読み込む。
    fn with_numbered_track(label: &str) -> (Fixture, FakeOutput) {
        let fake = FakeOutput::new(vec![speakers()]);
        let mut fixture = Fixture::with_audio(label, &fake, None);
        fixture.load_numbered("カラオケ音源");
        (fixture, fake)
    }
}

// ---- B1: 部品の並び ----

#[test]
fn b1_toolbar_has_the_parts_in_order() {
    let mut fixture = Fixture::new("tb-b1a");
    fixture.harness.run_steps(3);
    let toolbar = must(fixture.app().layout().toolbar, "toolbar");

    // 左から、履歴、再生コントローラーのボタン。 大きさは 32 × 32 px
    let names = [
        "元に戻す",
        "やり直す",
        "先頭へ",
        "停止",
        "再生",
        "ループ再生",
    ];
    let rects: Vec<egui::Rect> = names.iter().map(|name| fixture.button_rect(name)).collect();
    for (name, rect) in names.iter().zip(&rects) {
        assert_close(f64::from(rect.width()), 32.0, &format!("{name} の幅"));
        assert_close(f64::from(rect.height()), 32.0, &format!("{name} の高さ"));
        assert!(
            toolbar.contains_rect(*rect),
            "{name} はツールバーの中: {rect:?}"
        );
    }
    for pair in rects.windows(2) {
        assert!(pair[0].right() < pair[1].left(), "左から順: {pair:?}");
    }
    // 同じ区分のボタンの間は 4 px、区分の間は 12 px
    let gaps = [(0, 4.0), (1, 12.0), (2, 4.0), (3, 4.0), (4, 4.0)];
    for (index, expected) in gaps {
        assert_close(
            f64::from(rects[index + 1].left() - rects[index].right()),
            expected,
            &format!("{} と {} の間", names[index], names[index + 1]),
        );
    }

    // その右に表示 (再生位置、小節、BPM、拍子、キー)、さらに右端に比較の部品
    let position = fixture.label_rect("0:00.000");
    let bpm = fixture.label_rect("— BPM");
    let compare = fixture.label_rect("比較して聴く");
    let side_by_side = fixture.label_rect("左右で比較");
    // 再生コントローラーと表示の間も 12 px。 表示の枠の左端から文字までは、内側の余白 11 px と枠線 1 px
    assert_close(
        f64::from(position.left() - rects[5].right()),
        12.0 + 11.0 + 1.0,
        "再生コントローラーと表示の間",
    );
    let mut dashes: Vec<egui::Rect> = fixture
        .harness
        .query_all_by_label("—")
        .map(|node| node.rect())
        .collect();
    dashes.sort_by(|a, b| a.left().total_cmp(&b.left()));
    assert_eq!(dashes.len(), 1, "小節の `—`");
    let signature = fixture.label_rect("4/4");
    // キーの選択は有効で、キーがないときは `キーなし` を選んでいる
    let key = fixture.combo_with_value("キーなし").map(|node| node.rect());
    let key = must(key, "キーの選択");
    assert!(position.right() < dashes[0].left(), "小節は再生位置の右");
    assert!(dashes[0].right() < bpm.left(), "BPM は小節の右");
    assert!(bpm.right() < signature.left(), "拍子は BPM の右");
    assert!(signature.right() < key.left(), "キーは拍子の右");
    // 右端の比較の部品は、左から 比較して聴く → 比較対象の選択 → 左右で比較
    let target = fixture.combo_with_value("比較なし").map(|node| node.rect());
    let target = must(target, "比較対象の選択");
    assert!(key.right() < compare.left(), "比較して聴くは表示の右");
    assert!(
        compare.right() < target.left(),
        "比較対象は比較して聴くの右"
    );
    assert!(
        target.right() < side_by_side.left(),
        "左右で比較は比較対象の右"
    );
    assert!(
        toolbar.right() - side_by_side.right() < 16.0,
        "左右で比較は右端: {side_by_side:?} {toolbar:?}"
    );

    // 名前の文字は描かない (読み上げの名前はある)。 旧トランスポートのパネルのチェック「ループ」もない
    // (メニューバーは、ボタンの名前の文字を描く。 ツールバーより下だけを見る)
    let below_menu_bar =
        egui::Rect::from_min_max(egui::pos2(0.0, toolbar.top()), egui::pos2(1.0e6, 1.0e6));
    let texts = fixture.painted_texts_in(below_menu_bar);
    for name in names {
        assert_eq!(fixture.painted_label_count(name), 0, "{name}: ラベルがない");
        assert!(!texts.iter().any(|t| t == name), "{name}: {texts:?}");
    }
    assert!(!fixture.has_label("ループ"));
    // 停止中は「一時停止」の名前はない
    assert!(
        fixture
            .harness
            .query_by_role_and_label(Role::Button, "一時停止")
            .is_none()
    );
}

#[test]
fn b1_the_button_name_is_shown_as_a_tooltip_on_hover() {
    let mut fixture = Fixture::new("tb-b1b");
    fixture.harness.run_steps(3);
    // ホバーする前はツールチップのラベルがない
    assert_eq!(fixture.painted_label_count("先頭へ"), 0);
    let button = fixture.part(Role::Button, "先頭へ");
    button.hover();
    fixture.harness.run_steps(10);
    assert_eq!(
        fixture.painted_label_count("先頭へ"),
        1,
        "ホバーでツールチップに名前が出る"
    );
}

#[test]
fn a_disabled_button_also_shows_its_name_as_a_tooltip() {
    // 履歴がないため無効の `元に戻す`。 無効の部品でも、ホバーで名前が出る (`named_button` の共通の経路)
    let mut fixture = Fixture::new("tb-b1c");
    fixture.harness.run_steps(3);
    assert_eq!(fixture.painted_label_count("元に戻す"), 0);
    let button = fixture.part(Role::Button, "元に戻す");
    assert!(button.accesskit_node().is_disabled());
    button.hover();
    fixture.harness.run_steps(10);
    assert_eq!(fixture.painted_label_count("元に戻す"), 1);
}

#[test]
fn the_zoom_button_of_the_scrollbar_shows_its_name_as_a_tooltip_on_hover() {
    let mut fixture = Fixture::new("tb-b1d");
    fixture.harness.run_steps(3);
    assert_eq!(fixture.painted_label_count("拡大"), 0);
    fixture.part(Role::Button, "拡大").hover();
    fixture.harness.run_steps(10);
    assert_eq!(fixture.painted_label_count("拡大"), 1);
}

// ---- 再生のボタンの色 ----

impl Fixture {
    /// `button` の領域を塗っている長方形の色 (背景と、その上に重ねた色の両方)。
    fn fills_at(&self, button: egui::Rect) -> Vec<Color32> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(rect)
                    if (rect.rect.center() - button.center()).length() < 0.5
                        && (rect.rect.width() - button.width()).abs() < 0.5 =>
                {
                    Some(rect.fill)
                }
                _ => None,
            })
            .collect()
    }
}

/// 再生のボタンの色の literal。 通常 = 強調の色、ホバー = 明るく、押下 = 暗く。
const PLAY_NORMAL: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const PLAY_HOVER: Color32 = Color32::from_rgb(0xFF, 0xB2, 0x6A);
const PLAY_PRESSED: Color32 = Color32::from_rgb(0xE0, 0x86, 0x30);

#[test]
fn the_play_button_changes_its_color_on_hover_and_press() {
    let mut fixture = Fixture::new("tb-play-color");
    fixture.harness.run_steps(3);
    let rect = fixture.button_rect("再生");
    let fills = fixture.fills_at(rect);
    assert!(fills.contains(&PLAY_NORMAL), "通常: {fills:?}");
    assert!(!fills.contains(&PLAY_HOVER) && !fills.contains(&PLAY_PRESSED));

    fixture.hover(rect.center());
    let fills = fixture.fills_at(rect);
    assert!(fills.contains(&PLAY_HOVER), "ホバー: {fills:?}");
    assert!(!fills.contains(&PLAY_NORMAL) && !fills.contains(&PLAY_PRESSED));

    // 押している間 (離さない)
    fixture.harness.drag_at(rect.center());
    fixture.harness.step();
    let fills = fixture.fills_at(rect);
    assert!(fills.contains(&PLAY_PRESSED), "押下: {fills:?}");
    assert!(!fills.contains(&PLAY_NORMAL) && !fills.contains(&PLAY_HOVER));
}

// ---- R1: 部品の大きさ ----

/// 表示倍率ごとの画面。
fn sized_screens(label: &str) -> Vec<(String, Fixture)> {
    let mut screens = Vec::new();
    for pixels_per_point in SCALES {
        let fixture = screen_fixture(label, pixels_per_point);
        screens.push((format!("表示倍率 {pixels_per_point}"), fixture));
    }
    screens
}

/// 文が `text` で、中心が `area` の中にある、描いた文字。 1 つだけあること。
#[track_caller]
fn text_in(shapes: &[Shape], area: egui::Rect, text: &str) -> TextShape {
    let found: Vec<&TextShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(shape)
                if shape.galley.text() == text
                    && area.contains(shape.pos + shape.galley.size() / 2.0) =>
            {
                Some(shape)
            }
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1, "{area:?} の中の「{text}」");
    found[0].clone()
}

/// 高さ 32 の部品 `rect` の中の文 `text` が、左の余白 12 で、縦の中央にあること。 描いた文字を返す。
#[track_caller]
fn assert_part(shapes: &[Shape], rect: egui::Rect, text: &str, what: &str) -> TextShape {
    let what = format!("{what} の「{text}」");
    assert_close(f64::from(rect.height()), 32.0, &format!("{what} の高さ"));
    let painted = text_in(shapes, rect, text);
    let left = painted.pos.x - rect.left();
    assert!((left - 12.0).abs() <= 0.5, "{what}: 左の余白 {left}");
    let center = painted.pos.y + painted.galley.size().y / 2.0;
    assert!(
        (center - rect.center().y).abs() <= 1.0,
        "{what}: 縦の中央 {center} {rect:?}"
    );
    painted
}

/// 右の余白も 12 であること (幅が文に従う部品)。
#[track_caller]
fn assert_right_padding(rect: egui::Rect, painted: &TextShape, what: &str) {
    let padding = rect.width() - painted.galley.size().x;
    assert!(
        (padding - 24.0).abs() <= 0.5,
        "{what}: 左右の余白の和 {padding}"
    );
}

/// `area` の中の、枠線 1 px の `#2A2F3A` の四角 (表示の部品の枠)。 1 つだけあること。
#[track_caller]
fn readout_frame(
    shapes: &[Shape],
    area: egui::Rect,
    inside: egui::Rect,
) -> egui::epaint::RectShape {
    let border = egui::Stroke::new(1.0, Color32::from_rgb(0x2A, 0x2F, 0x3A));
    let found: Vec<&egui::epaint::RectShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape)
                if shape.stroke == border
                    && area.contains_rect(shape.rect)
                    && shape.rect.contains(inside.center()) =>
            {
                Some(shape)
            }
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1, "{inside:?} を囲む表示の枠");
    found[0].clone()
}

#[test]
fn r1_the_toolbar_icon_buttons_are_32_square() {
    for (screen, fixture) in sized_screens("tb-r1a") {
        for name in [
            "元に戻す",
            "やり直す",
            "先頭へ",
            "停止",
            "再生",
            "ループ再生",
        ] {
            let rect = fixture.button_rect(name);
            assert_close(
                f64::from(rect.width()),
                32.0,
                &format!("{screen}: {name} の幅"),
            );
            assert_close(
                f64::from(rect.height()),
                32.0,
                &format!("{screen}: {name} の高さ"),
            );
        }
        // アイコンのボタンの背景の角は 18
        for name in [
            "元に戻す",
            "やり直す",
            "先頭へ",
            "停止",
            "再生",
            "ループ再生",
        ] {
            let rect = fixture.button_rect(name);
            let corners = corners_at(&painted_shapes(&fixture.harness), rect);
            assert!(
                !corners.is_empty()
                    && corners
                        .iter()
                        .all(|(_, corner)| *corner == egui::CornerRadius::same(18)),
                "{screen}: {name} の角 {corners:?}"
            );
        }
        // 再生のボタンの背景は、両端が丸い形 (角 18)
        let play = fixture.button_rect("再生");
        let corners: Vec<egui::CornerRadius> = corners_at(&painted_shapes(&fixture.harness), play)
            .into_iter()
            .filter(|(fill, _)| *fill == PLAY_NORMAL)
            .map(|(_, corner)| corner)
            .collect();
        assert_eq!(
            corners,
            [egui::CornerRadius::same(18)],
            "{screen}: 再生の角"
        );
    }
}

#[test]
fn r1_the_readouts_the_tempo_buttons_and_the_selects_are_32_high_with_12_px_margins() {
    for (screen, fixture) in sized_screens("tb-r1b") {
        let toolbar = must(fixture.app().layout().toolbar, "toolbar");
        let shapes = painted_shapes(&fixture.harness);

        // 再生位置と、小節と拍の表示。 枠は角 18
        for (text, label) in [("0:00.000", "再生位置"), ("—", "小節と拍")] {
            let frame = readout_frame(&shapes, toolbar, fixture.label_rect(text));
            assert_part(&shapes, frame.rect, text, &screen);
            assert_eq!(
                frame.corner_radius,
                egui::CornerRadius::same(18),
                "{screen}: {label} の角"
            );
        }
        // BPM と拍子のボタン
        for text in ["— BPM", "4/4"] {
            let rect = fixture.button_rect(text);
            let painted = assert_part(&shapes, rect, text, &screen);
            assert_right_padding(rect, &painted, &format!("{screen}: {text}"));
        }
        // キーと比較対象の選択
        for text in ["キーなし", "比較なし"] {
            let rect = must(fixture.combo_with_value(text).map(|node| node.rect()), text);
            assert_part(&shapes, rect, text, &screen);
            assert_eq!(
                corners_at(&shapes, rect)
                    .into_iter()
                    .map(|(_, corner)| corner)
                    .collect::<Vec<_>>(),
                [egui::CornerRadius::same(18)],
                "{screen}: {text} の角"
            );
        }
    }
}

#[test]
fn r1_the_compare_select_has_the_same_width_for_every_target() {
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let builder = with_app_fonts(
            Harness::builder()
                .with_size(vec2(1280.0, 100.0))
                .with_pixels_per_point(pixels_per_point),
        );
        let mut harness = builder.build_ui_state(
            |ui, target: &mut CompareTarget| {
                toolbar::show(ui, &toolbar_state(*target));
            },
            CompareTarget::None,
        );
        theme::apply(&harness.ctx);
        let mut widths = Vec::new();
        for (target, label) in [
            (CompareTarget::None, "比較なし"),
            (CompareTarget::Uncorrected, "補正前"),
            (CompareTarget::Original, "オリジナル"),
        ] {
            *harness.state_mut() = target;
            harness.run();
            let rect = harness
                .query_all_by_role(Role::ComboBox)
                .find(|node| node.accesskit_node().value().as_deref() == Some(label))
                .map(|node| node.rect());
            let rect = must(rect, label);
            let painted = assert_part(&painted_shapes(&harness), rect, label, &what);
            assert!(!painted.galley.elided, "{what}: 「{label}」は省かない");
            // 文の右に、印との間・印・右の余白 12 が残る
            let rest = rect.right() - (painted.pos.x + painted.galley.size().x);
            assert!(rest >= 12.0 + 14.0, "{what}: 「{label}」の右の残り {rest}");
            widths.push(rect.width());
        }
        assert!(
            widths.iter().all(|width| (width - widths[0]).abs() < 0.1),
            "{what}: 同じ幅 {widths:?}"
        );
    }
}

/// 何も読み込んでいないときのツールバーの状態で、比較対象が `compare_target` のもの。
fn toolbar_state(compare_target: CompareTarget) -> ToolbarState {
    ToolbarState {
        can_undo: false,
        can_redo: false,
        playing: false,
        looping: false,
        position: "0:00.000".to_string(),
        bar_beat: "—".to_string(),
        bpm: "— BPM".to_string(),
        time_signature: "4/4",
        tempo_window_open: false,
        key: SongKey::default(),
        compare_target,
        split_compare: false,
    }
}

// ---- B2: 元に戻す・やり直す ----

#[test]
fn b2_toolbar_undo_uses_the_project_length_of_the_same_frame() {
    // 20 秒のトラックを読み込み、表示開始時刻を上限 10 秒 (= 20 − 10) にする。 読み込みを元に戻すとプロジェクトの長さが
    // 0 になり、表示開始時刻の上限も 0 になる。 元に戻したフレームの表示に、そのフレームの長さを使う
    let mut fixture = Fixture::new("tb-b2c");
    fixture.load_long_tracks(1);
    fixture.calibrate_default(Some(1000.0));
    fixture.harness.state_mut().set_view_start(Seconds(10.0));
    fixture.harness.run();
    assert_eq!(fixture.app().viewport().start_sec, Seconds(10.0));

    fixture.part(Role::Button, "元に戻す").click();
    fixture.harness.step();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.app().viewport().start_sec, Seconds(0.0));
}

#[test]
fn b2_undo_redo_buttons_follow_history() {
    let mut fixture = Fixture::new("tb-b2a");
    fixture.show_detail();
    let disabled = |fixture: &Fixture, name: &str| {
        fixture
            .part(Role::Button, name)
            .accesskit_node()
            .is_disabled()
    };
    // 履歴 0 件: どちらも無効
    assert_eq!(fixture.history(), 0);
    assert!(disabled(&fixture, "元に戻す"));
    assert!(disabled(&fixture, "やり直す"));

    // 履歴 1 件 (トラックの追加): 元に戻すが有効
    fixture.load_wav("sine.wav", 44100, 44100);
    assert_eq!(fixture.history(), 1);
    assert!(!disabled(&fixture, "元に戻す"));
    assert!(disabled(&fixture, "やり直す"));

    // 名前を変える編集の後、押すと Undo し、やり直すで Redo する
    fixture.rename_selected("renamed");
    assert_eq!(fixture.track_at(0).name, "renamed");
    fixture.click_button("元に戻す");
    assert_eq!(fixture.track_at(0).name, "sine");
    assert!(!disabled(&fixture, "やり直す"));
    fixture.click_button("やり直す");
    assert_eq!(fixture.track_at(0).name, "renamed");
    assert!(disabled(&fixture, "やり直す"));
}

#[test]
fn b2_undo_commits_the_pending_input_before_undoing() {
    let mut fixture = Fixture::new("tb-b2b");
    fixture.show_detail();
    fixture.load_wav("sine.wav", 44100, 44100);
    fixture.click_row(0);
    // 名前の欄に未確定の入力がある (Enter を押していない)
    fixture.replace_text("名前", "typed");
    assert_eq!(fixture.track_at(0).name, "sine");
    assert_eq!(fixture.history(), 1);

    fixture.click_button("元に戻す");
    // 入力を確定した版 (名前 typed) が履歴に積まれ、それが戻る。 名前は元の `sine`、やり直すと `typed`
    assert_eq!(fixture.track_at(0).name, "sine");
    assert!(fixture.session().can_redo());
    fixture.click_button("やり直す");
    assert_eq!(fixture.track_at(0).name, "typed");
}

// ---- B3: 再生・一時停止・停止・ループ再生 ----

#[test]
fn b3_play_button_toggles_and_others_match_f004() {
    let (mut fixture, fake) = Fixture::with_numbered_track("tb-b3a");
    let has_button = |fixture: &Fixture, name: &str| fixture.has_button(name);
    assert!(has_button(&fixture, "再生"));
    assert!(!has_button(&fixture, "一時停止"));

    fixture.press("再生");
    fixture.settle();
    assert!(fixture.session().is_playing());
    assert!(!has_button(&fixture, "再生"));
    assert!(has_button(&fixture, "一時停止"));
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.harness.run_steps(2);
    assert_eq!(fixture.session().playhead_frames(), 1024);

    // 一時停止: 再生位置はその場に留まる。 名前は `再生` に戻る
    fixture.press("一時停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 1024);
    assert!(has_button(&fixture, "再生"));
    assert!(!has_button(&fixture, "一時停止"));

    // 再生は停めた位置から再開し、停止は再生の開始位置 (1024) に戻る (f004 の「停止」と同じ)
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024)[0], 0.0156402587890625);
    fixture.harness.run_steps(2);
    fixture.press("停止");
    assert!(!fixture.session().is_playing());
    assert_eq!(fixture.session().playhead_frames(), 1024);
}

#[test]
fn b3_loop_button_switches_looping() {
    let mut fixture = Fixture::new("tb-b3b");
    let toggled = |fixture: &Fixture, name: &'static str| {
        fixture.part(Role::Button, name).accesskit_node().toggled()
    };
    assert!(!fixture.session().is_looping());
    // オフ: 押した状態ではない。 ほかのボタンは切り替えの状態を持たない
    assert_eq!(toggled(&fixture, "ループ再生"), Some(Toggled::False));
    assert_eq!(toggled(&fixture, "再生"), None);
    fixture.press("ループ再生");
    assert!(fixture.session().is_looping());
    assert_eq!(toggled(&fixture, "ループ再生"), Some(Toggled::True));
    fixture.press("ループ再生");
    assert!(!fixture.session().is_looping());
    assert_eq!(toggled(&fixture, "ループ再生"), Some(Toggled::False));
}

// ---- B4: 先頭へ ----

#[test]
fn b4_to_start_seeks_to_zero() {
    // (a) 停止中: 範囲選択と再生位置が 0 でない状態から
    let (mut fixture, _fake) = Fixture::with_numbered_track("tb-b4a");
    fixture.click_ruler(50.0);
    fixture.drag_ruler(50.0, 75.0);
    assert_eq!(fixture.session().playhead_frames(), 24000);
    assert_eq!(
        fixture.app().selection(),
        Some((Seconds(0.5), Seconds(0.75)))
    );
    fixture.press("先頭へ");
    assert_eq!(fixture.session().playhead_frames(), 0);
    assert_eq!(fixture.app().playhead(), Seconds(0.0));
    assert_eq!(fixture.app().selection(), None);
    assert!(!fixture.session().is_playing());

    // (b) 再生中: 再生中のまま、再生位置が 0 付近から進む
    let (mut fixture, fake) = Fixture::with_numbered_track("tb-b4b");
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 1024).len(), 1024);
    fixture.press("先頭へ");
    assert!(fixture.session().is_playing());
    // 0 から続ける: フレーム 0 のサンプルは 1 ÷ 65536
    assert_eq!(read_left(&fake, 256)[0], 0.0000152587890625);
    fixture.harness.run_steps(2);
    assert_eq!(fixture.session().playhead_frames(), 256);
}

// ---- B5: 表示 ----

#[test]
fn b5_readouts_show_placeholders() {
    let mut fixture = Fixture::new("tb-b5");
    let check = |fixture: &Fixture, when: &str| {
        assert_eq!(fixture.label_count("0:00.000"), 1, "{when}: 再生位置");
        assert_eq!(fixture.label_count("— BPM"), 1, "{when}: BPM");
        // テンポがないので、小節は `—`、拍子は `4/4`。 キーは `—` ではなく、有効な選択で `キーなし` を選んでいる
        assert_eq!(fixture.painted_label_count("—"), 1, "{when}: 小節");
        assert_eq!(fixture.label_count("4/4"), 1, "{when}: 拍子");
        assert!(
            fixture.combo_with_value("—").is_none(),
            "{when}: `—` を選んでいる選択はない"
        );
        let key = fixture.combo_with_value("キーなし");
        assert!(key.is_some(), "{when}: キーの選択がある");
        assert!(
            key.is_some_and(|node| !node.accesskit_node().is_disabled()),
            "{when}: キーの選択は有効"
        );
    };
    fixture.harness.run_steps(3);
    check(&fixture, "起動直後");
    fixture.load_wav("sine.wav", 44100, 44100);
    check(&fixture, "トラックを読み込んだ後");
}

// ---- B6: 比較の部品 ----

#[test]
fn b6_compare_parts_are_enabled_and_original_is_disabled() {
    let mut fixture = Fixture::new("tb-b6");
    fixture.harness.run_steps(3);
    // 一覧は有効で、`比較なし` を選んでいる
    let combo = fixture.combo_with_value("比較なし");
    assert!(combo.is_some(), "比較対象の選択が `比較なし` を表示する");
    assert!(combo.is_some_and(|node| !node.accesskit_node().is_disabled()));

    // 「左右で比較」は有効でオフ
    let checkbox = fixture.part(Role::CheckBox, "左右で比較");
    assert!(!checkbox.accesskit_node().is_disabled());
    assert_eq!(checkbox.accesskit_node().toggled(), Some(Toggled::False));

    // 押すと選択肢が開く。 `比較なし` と `補正前` は選べ、`オリジナル` は選べない (無効)
    if let Some(node) = fixture.combo_with_value("比較なし") {
        node.click();
    }
    fixture.harness.run_steps(3);
    let choices: Vec<(String, bool)> = fixture
        .popup_choices()
        .iter()
        .map(|node| {
            (
                node.accesskit_node().label().unwrap_or_default(),
                node.accesskit_node().is_disabled(),
            )
        })
        .collect();
    assert_eq!(
        choices,
        [
            ("比較なし".to_string(), false),
            ("補正前".to_string(), false),
            ("オリジナル".to_string(), true),
        ]
    );
}

// ---- B9: 「表示」メニューと表示設定 ----

#[test]
fn b9_view_menu_has_no_toolbar_or_transport_items() {
    let mut fixture = Fixture::new("tb-b9a");
    fixture.open_menu(&["表示", "パネル"]);
    for item in ["トラック一覧", "右ペイン"] {
        assert!(fixture.has_label(item), "「{item}」がある");
    }
    for item in ["ツールバー", "トランスポート", "ステータス表示"] {
        assert!(!fixture.has_label(item), "「{item}」はない");
    }
}

#[test]
fn b9_opening_a_project_with_hidden_toolbar_shows_it_and_saving_writes_true() {
    let mut fixture = Fixture::new("tb-b9b");
    let source = fixture.write_a();
    let dir = make_project(fixture.tmp.path(), "hidden", &[&source], &[]);
    edit_project(&dir, |text| {
        set_value(&set_value(text, "toolbar", "false"), "transport", "false")
    });
    fixture.open_dir(&dir);
    // 値が `false` でも開け、ツールバーが表示される
    assert!(fixture.app().layout().toolbar.is_some());
    assert!(fixture.has_label("0:00.000"));

    // 保存した project.json の 2 つの値は true
    let saved = fixture.save_as("shown");
    let text = std::fs::read_to_string(saved.join("project.json")).unwrap();
    assert!(text.contains("\"toolbar\": true"), "{text}");
    assert!(text.contains("\"transport\": true"), "{text}");
}

#[test]
fn b9_the_toolbar_is_shown_for_every_pair_of_saved_values() {
    // 開いたファイルの toolbar・transport の値が true と false のどちらの組み合わせでも、ツールバーが表示される
    for (toolbar, transport) in [("true", "true"), ("true", "false"), ("false", "true")] {
        let mut fixture = Fixture::new("tb-b9d");
        let source = fixture.write_a();
        let dir = make_project(fixture.tmp.path(), "pair", &[&source], &[]);
        // 書き出した値はどちらも true。 false の側だけを書き換える (書き換えで内容が変わらないとテストが失敗するため)
        for (key, value) in [("toolbar", toolbar), ("transport", transport)] {
            if value == "false" {
                edit_project(&dir, |text| set_value(text, key, "false"));
            }
        }
        fixture.open_dir(&dir);
        assert!(
            fixture.app().layout().toolbar.is_some(),
            "toolbar={toolbar} transport={transport}"
        );
        assert!(fixture.has_label("0:00.000"), "{toolbar} {transport}");
    }
}

#[test]
fn b9_saving_keeps_the_other_panel_values() {
    let mut fixture = Fixture::new("tb-b9c");
    fixture.load_wav("sine.wav", 44100, 44100);
    fixture.toggle_panel("右ペイン");
    let saved = fixture.save_as("view");
    let text = std::fs::read_to_string(saved.join("project.json")).unwrap();
    assert!(text.contains("\"toolbar\": true"), "{text}");
    assert!(text.contains("\"inspector\": false"), "{text}");
    assert!(text.contains("\"transport\": true"), "{text}");
}

// ---- B12: 有効な部品 ----

#[test]
fn b12_only_the_expected_toolbar_parts_are_enabled() {
    let mut fixture = Fixture::new("tb-b12");
    fixture.harness.run_steps(3);
    // キーの選択は選んでいる文言 (キーがないときは `キーなし`) を名前とする
    // 比較の部品 (比較対象の選択と「左右で比較」) も有効 (f078)
    // BPM と拍子は「テンポと拍子」の画面を開くボタン (f132)
    let base = [
        "先頭へ",
        "停止",
        "再生",
        "ループ再生",
        "— BPM",
        "4/4",
        "キーなし",
        "比較なし",
        "左右で比較",
    ];
    // 履歴 0 件
    assert_eq!(fixture.history(), 0);
    let expected: std::collections::BTreeSet<String> =
        base.iter().map(|name| (*name).to_string()).collect();
    assert_eq!(fixture.enabled_toolbar_parts(), expected);

    // 履歴 1 件: 元に戻すが加わる
    fixture.load_wav("sine.wav", 44100, 44100);
    assert_eq!(fixture.history(), 1);
    let mut expected = expected;
    expected.insert("元に戻す".to_string());
    assert_eq!(fixture.enabled_toolbar_parts(), expected);

    // 読み込みを元に戻した状態 (戻せる履歴 0 件、やり直せる履歴 1 件): 元に戻すが外れ、やり直すが加わる
    fixture.click_button("元に戻す");
    assert_eq!(fixture.history(), 0);
    assert!(fixture.session().can_redo());
    expected.remove("元に戻す");
    expected.insert("やり直す".to_string());
    assert_eq!(fixture.enabled_toolbar_parts(), expected);
}

// ---- f131 B8〜B10: 小節と拍、BPM、拍子 ----

/// 48000 Hz の出力の 1 フレーム (秒)。
const OUTPUT_FRAME: f64 = 1.0 / 48000.0;

impl Fixture {
    /// ツールバーの (小節と拍, BPM, 拍子) の文字。 再生位置の欄の右の、欄 (ラベル) 1 つとボタン 2 つ。
    pub(super) fn tempo_readouts(&self) -> [String; 3] {
        let toolbar = must(self.app().layout().toolbar, "toolbar").expand(1.0);
        // (左端, ラベルか, 文字)。 ラベルは文字を値に、ボタンは名前に持つ
        let mut parts: Vec<(f32, bool, String)> = self
            .harness
            .root()
            .children_recursive()
            .filter(|node| {
                matches!(node.accesskit_node().role(), Role::Label | Role::Button)
                    && node.accesskit_node().bounding_box().is_some()
                    && toolbar.contains_rect(node.rect())
            })
            .map(|node| {
                let access = node.accesskit_node();
                let is_label = access.role() == Role::Label;
                let text = if is_label {
                    access.value()
                } else {
                    access.label()
                };
                (node.rect().left(), is_label, text.unwrap_or_default())
            })
            .collect();
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        // 左の履歴と再生のボタンを除くため、最初の欄 (再生位置) から数える
        let position = parts.iter().position(|(_, is_label, _)| *is_label);
        let text = |index: usize| {
            position
                .and_then(|position| parts.get(position + index))
                .map(|(_, _, text)| text.clone())
                .unwrap_or_default()
        };
        [text(1), text(2), text(3)]
    }

    #[track_caller]
    fn assert_readouts(&self, expected: [&str; 3], what: &str) {
        assert_eq!(self.tempo_readouts(), expected, "{what}");
    }

    #[track_caller]
    pub(super) fn apply_tempo(&mut self, command: Command) {
        assert!(self.session_mut().apply(command), "テンポの操作が効く");
        self.harness.run();
    }

    /// 出力時刻 `at` の区切りの BPM を手の値にする。
    #[track_caller]
    pub(super) fn set_bpm(&mut self, at: f64, bpm: f64) {
        self.apply_tempo(Command::SetTempoBpm {
            at: Seconds(at),
            bpm,
            keep_beats: false,
        });
    }

    pub(super) fn seek_to(&mut self, seconds: f64) {
        self.session_mut().seek(Seconds(seconds));
        self.harness.run();
    }

    /// 長さ `seconds` 秒の無音のカラオケ音源を読み込む。
    pub(super) fn load_silent_karaoke(&mut self, seconds: u32) {
        let path = self.tmp.write("karaoke.wav", &silent_wav(seconds, &[]));
        self.start_load("カラオケ音源", &path);
        self.wait_jobs_and_reopen();
    }

    /// (始まり, BPM) の区切りの列を、カラオケの判定値にする。 小節の頭は区切りの始まり (最初は 0 秒)。
    #[track_caller]
    pub(super) fn detect_tempo(&mut self, list: &[(Option<f64>, f64)]) {
        let sections = list
            .iter()
            .map(|&(start, bpm)| TempoSection {
                start: start.map(Seconds),
                bpm,
                bar_start: Seconds(start.unwrap_or(0.0)),
                on_detected_beats: false,
            })
            .collect();
        let tempo = TempoSections::new(sections);
        assert!(tempo.is_some(), "区切りの条件を満たす");
        let track = self.track_id(0);
        let source = self.track_at(0).source;
        self.apply_tempo(Command::ApplyKaraokeAnalysis {
            track,
            source,
            tempo,
            key: None,
        });
    }
}

#[test]
fn b8_the_toolbar_shows_the_bar_and_beat_at_the_playhead() {
    let mut fixture = Fixture::new("tb-grid-b8");
    fixture.assert_readouts(["—", "— BPM", "4/4"], "テンポなし");

    fixture.set_bpm(0.0, 120.0);
    fixture.seek_to(2.0);
    fixture.assert_readouts(["2 小節 1 拍", "120 BPM", "4/4"], "小節の頭");
    fixture.seek_to(2.0 - OUTPUT_FRAME);
    fixture.assert_readouts(["1 小節 4 拍", "120 BPM", "4/4"], "小節の頭の直前");

    // 小節の頭を 1 秒に置くと、その前は番号がない
    fixture.apply_tempo(Command::SetBarStart { at: Seconds(1.0) });
    fixture.seek_to(1.0 - OUTPUT_FRAME);
    fixture.assert_readouts(["—", "120 BPM", "4/4"], "番号のない所");
    fixture.seek_to(1.0);
    fixture.assert_readouts(["1 小節 1 拍", "120 BPM", "4/4"], "最初の小節");

    // 6/8 は 8 分音符 6 つ
    fixture.apply_tempo(Command::SetBarStart { at: Seconds(0.0) });
    fixture.apply_tempo(Command::SetTimeSignature {
        time_signature: TimeSignature::SixEight,
    });
    fixture.seek_to(1.25);
    fixture.assert_readouts(["1 小節 6 拍", "120 BPM", "6/8"], "6 番目の拍");
    fixture.seek_to(1.5);
    fixture.assert_readouts(["2 小節 1 拍", "120 BPM", "6/8"], "次の小節");
}

#[test]
fn b8_the_bar_and_beat_follow_the_playhead_while_playing() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("tb-grid-b8-play", &fake, None);
    fixture.load_silent_karaoke(20);
    fixture.set_bpm(0.0, 120.0);
    fixture.press("再生");
    fixture.settle();
    assert_eq!(read_left(&fake, 96_000).len(), 96_000);
    fixture.harness.run_steps(2);
    assert!(fixture.session().is_playing());
    fixture.assert_readouts(["2 小節 1 拍", "120 BPM", "4/4"], "2 秒");
    assert_eq!(read_left(&fake, 24_000).len(), 24_000);
    fixture.harness.run_steps(2);
    fixture.assert_readouts(["2 小節 2 拍", "120 BPM", "4/4"], "2.5 秒");
}

#[test]
fn b9_the_bpm_is_that_of_the_section_at_the_playhead() {
    let mut fixture = Fixture::new("tb-grid-b9");
    fixture.load_silent_karaoke(20);
    fixture.detect_tempo(&[(None, 114.0), (Some(9.0), 60.0)]);
    fixture.seek_to(9.0 - OUTPUT_FRAME);
    assert_eq!(fixture.tempo_readouts()[1], "114 BPM 推定", "境の直前");
    fixture.seek_to(9.0);
    assert_eq!(fixture.tempo_readouts()[1], "60 BPM 推定", "境");

    // 手の値があれば `推定` を付けない
    fixture.set_bpm(9.0, 90.0);
    assert_eq!(fixture.tempo_readouts()[1], "90 BPM", "手の値");
    fixture.seek_to(0.0);
    assert_eq!(
        fixture.tempo_readouts()[1],
        "114 BPM",
        "手の値の列の 1 つ目"
    );
}

#[test]
fn b10_hiding_the_lines_keeps_the_readouts() {
    let mut fixture = Fixture::new("tb-grid-b10");
    fixture.set_bpm(0.0, 120.0);
    fixture.seek_to(2.0);
    fixture.choose_menu_check("表示", "小節と拍の線");
    fixture.harness.run();
    fixture.assert_readouts(["2 小節 1 拍", "120 BPM", "4/4"], "線を消した後");
}

#[test]
fn the_bar_and_beat_readout_keeps_the_parts_behind_it_still() {
    let mut fixture = Fixture::new("tb-grid-width");
    fixture.load_silent_karaoke(200);
    fixture.set_bpm(0.0, 120.0);
    let bpm_left = |fixture: &Fixture| fixture.label_rect("120 BPM").left();
    fixture.seek_to(16.0);
    assert_eq!(fixture.tempo_readouts()[0], "9 小節 1 拍");
    let left = bpm_left(&fixture);
    for (seconds, text) in [(18.0, "10 小節 1 拍"), (198.0, "100 小節 1 拍")] {
        fixture.seek_to(seconds);
        assert_eq!(fixture.tempo_readouts()[0], text);
        assert_close(f64::from(bpm_left(&fixture)), f64::from(left), text);
    }
    // 番号のない所の `—` も同じ幅
    fixture.apply_tempo(Command::SetBarStart { at: Seconds(1.0) });
    fixture.seek_to(0.0);
    assert_eq!(fixture.tempo_readouts()[0], "—");
    assert_close(f64::from(bpm_left(&fixture)), f64::from(left), "`—`");
}

#[test]
fn the_longest_readouts_do_not_reach_the_compare_parts_at_1280_px() {
    let mut fixture = Fixture::new("tb-grid-1280");
    fixture.load_silent_karaoke(200);
    fixture.detect_tempo(&[(None, 120.25)]);
    // キーも最も長い表示 (`F# major 推定`) にする
    let key_of = |tonic, mode| MusicalKey::new(tonic, mode).expect("主音の番号は 0 以上 11 以下");
    fixture.detect_keys([
        key_of(6, KeyMode::Major),
        key_of(3, KeyMode::Minor),
        key_of(11, KeyMode::Major),
    ]);
    fixture.apply_tempo(Command::SetTimeSignature {
        time_signature: TimeSignature::SixEight,
    });
    fixture.resize_keeping_lower_height(egui::vec2(1280.0, 800.0));
    // 6/8 の 100 小節目の 6 拍目は 149.439 秒から 149.688 秒の前まで
    fixture.seek_to(149.5);
    fixture.assert_readouts(["100 小節 6 拍", "120.25 BPM 推定", "6/8"], "最も長い表示");
    let toolbar = must(fixture.app().layout().toolbar, "toolbar");
    assert!(toolbar.width() <= 1280.0, "{toolbar:?}");
    let key = fixture
        .combo_with_value("F# major 推定")
        .map(|node| node.rect());
    let key = must(key, "キーの選択");
    let compare = fixture.label_rect("比較して聴く");
    assert!(key.right() < compare.left(), "{key:?} {compare:?}");
}
