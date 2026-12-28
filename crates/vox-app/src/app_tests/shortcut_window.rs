//! 「ショートカット一覧」ウィンドウの画面のテスト (feature doc f152 の H1・H4・H5)。

use egui::Key;
use egui::accesskit::Role;

use super::*;

const TITLE: &str = "ショートカット一覧";
/// 本文の左端の、ウィンドウの左端からの距離 (px)。 線の 1 px と余白の 24 px。
const BODY_LEFT: f32 = 25.0;

/// 「どの画面でも」の行 (キー, 説明)。
const ANYWHERE: [(&str, &str); 5] = [
    ("Ctrl+S", "プロジェクトを保存する"),
    ("Ctrl+Z", "元に戻す"),
    ("Ctrl+Y", "やり直す"),
    ("Ctrl+Shift+Z", "やり直す"),
    ("Space", "再生する、一時停止する"),
];

/// 「ボーカル編集で」の行 (キー, 説明)。
const VOCAL_EDITOR: [(&str, &str); 15] = [
    ("Ctrl+A", "すべての音符を選ぶ"),
    ("Esc", "音符の選択をやめる"),
    ("↑", "選んだ音符を高くする"),
    ("↓", "選んだ音符を低くする"),
    (
        "Alt+↑",
        "「半音に合わせる」を逆にして、選んだ音符を高くする",
    ),
    (
        "Alt+↓",
        "「半音に合わせる」を逆にして、選んだ音符を低くする",
    ),
    ("Shift+↑", "選んだ音符を少しだけ高くする"),
    ("Shift+↓", "選んだ音符を少しだけ低くする"),
    ("←", "選んだ音符を前へ動かす"),
    ("→", "選んだ音符を後ろへ動かす"),
    ("Shift+←", "選んだ音符を少しだけ前へ動かす"),
    ("Shift+→", "選んだ音符を少しだけ後ろへ動かす"),
    ("S", "ポインターの位置で音符を分ける"),
    ("J", "選んだ音符をつなげる"),
    ("Delete", "選んだ音符を無音にする"),
];

/// マウスの操作の行 (場所, 操作, 説明)。 場所は、まとまりの最初の行だけに出す。
const MOUSE: [(&str, &str, &str); 17] = [
    ("時間の目盛り", "クリック", "再生する位置を移す"),
    ("", "ドラッグ", "範囲を選ぶ"),
    ("", "ピンクの帯の端をドラッグ", "ループ範囲を直す"),
    ("タイムライン", "Ctrl+ホイール", "横に拡大・縮小する"),
    ("", "Shift+ホイール", "左右に動かす"),
    ("", "中ボタンのクリック", "再生する位置を移す"),
    ("", "波形を左右にドラッグ", "トラックの開始位置を動かす"),
    ("音符", "クリック", "音符を選ぶ"),
    ("", "Ctrl+クリック", "選ぶ音符を足す、外す"),
    (
        "",
        "Shift+クリック",
        "前に選んだ音符から、押した音符までを選ぶ",
    ),
    ("", "何もない所をドラッグ", "囲んだ音符を選ぶ"),
    ("", "上下にドラッグ", "音の高さを変える"),
    ("", "左右にドラッグ", "歌い始めの位置を変える"),
    ("", "右端を左右にドラッグ", "長さを変える"),
    (
        "",
        "Alt を押しながらドラッグ",
        "「半音に合わせる」「拍に合わせる」を逆にする",
    ),
    (
        "",
        "右クリック",
        "分ける、つなげる、無音にするなどのメニューを開く",
    ),
    (
        "ウィンドウ",
        "音声ファイルをドロップ",
        "歌ってみたボーカルとして読み込む",
    ),
];

/// 本文の 1 行。 左から順の (本文の左端からの位置 px, 文)。
type Row = Vec<(i32, String)>;

fn heading_row(text: &str) -> Row {
    vec![(0, text.to_string())]
}

/// 開いているウィンドウがある前提で、その中の文と領域を返す (題は除く)。
impl Fixture {
    #[track_caller]
    fn choose_shortcuts(&mut self) {
        self.click_menu("ヘルプ");
        self.press(TITLE);
    }

    fn shortcut_window_count(&self) -> usize {
        self.harness
            .query_all_by_role_and_label(Role::Window, TITLE)
            .count()
    }

    #[track_caller]
    fn shortcut_window_rect(&self) -> egui::Rect {
        assert_eq!(self.shortcut_window_count(), 1, "ウィンドウが開いている");
        self.harness
            .get_by_role_and_label(Role::Window, TITLE)
            .rect()
    }

    /// 本文の文と、その領域。
    #[track_caller]
    fn shortcut_texts(&self) -> Vec<(String, egui::Rect)> {
        assert_eq!(self.shortcut_window_count(), 1, "ウィンドウが開いている");
        self.harness
            .get_by_role_and_label(Role::Window, TITLE)
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::Label)
            .filter_map(|node| node_text(&node).map(|text| (text, node.rect())))
            .filter(|(text, _)| !text.is_empty() && text != TITLE)
            .collect()
    }

    /// 本文の文を、行ごとに分けたもの (上の行から順)。
    #[track_caller]
    fn shortcut_rows(&self) -> Vec<Row> {
        let body_left = self.shortcut_window_rect().left() + BODY_LEFT;
        let mut texts = self.shortcut_texts();
        texts.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        let mut rows: Vec<Vec<(String, egui::Rect)>> = Vec::new();
        for (text, rect) in texts {
            match rows.last_mut() {
                Some(row) if (rect.top() - row[0].1.top()).abs() < 4.0 => row.push((text, rect)),
                _ => rows.push(vec![(text, rect)]),
            }
        }
        rows.into_iter()
            .map(|mut row| {
                row.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
                row.into_iter()
                    .map(|(text, rect)| ((rect.left() - body_left).round() as i32, text))
                    .collect()
            })
            .collect()
    }
}

// ---- H4: キーの一覧 ----

#[test]
fn h4_the_keys_are_listed_under_the_two_headings_with_the_description_beside_them() {
    let mut fixture = Fixture::new("sw-h4");
    assert_eq!(fixture.shortcut_window_count(), 0);

    fixture.choose_shortcuts();

    // 列の位置は、キーの列 124 px と列の間 12 px
    let key_row =
        |(key, description): (&str, &str)| vec![(0, key.to_string()), (136, description.into())];
    let mut expected = vec![heading_row("どの画面でも")];
    expected.extend(ANYWHERE.map(key_row));
    expected.push(heading_row("ボーカル編集で"));
    expected.extend(VOCAL_EDITOR.map(key_row));
    expected.push(heading_row("マウスの操作"));
    let rows = fixture.shortcut_rows();
    assert_eq!(rows.get(..expected.len()), Some(expected.as_slice()));
}

#[test]
fn h4_the_headings_are_16_px_and_the_table_is_14_px() {
    let mut fixture = Fixture::new("sw-h4-size");
    fixture.choose_shortcuts();

    let texts = fixture.shortcut_texts();
    let heights = [16.0, 14.0].map(|size| text_row_height(&fixture.harness.ctx, size));
    for (text, height) in [
        ("どの画面でも", heights[0]),
        ("ボーカル編集で", heights[0]),
        ("マウスの操作", heights[0]),
        ("Ctrl+S", heights[1]),
        ("プロジェクトを保存する", heights[1]),
    ] {
        let found = texts.iter().find(|(shown, _)| shown == text);
        let actual = found.map_or(f32::NAN, |(_, rect)| rect.height());
        assert!(
            (actual - height).abs() <= 0.5,
            "{text}: 文字の行の高さ {actual}"
        );
    }
    let heading = fixture.shapes().into_iter().find_map(|shape| match shape {
        Shape::Text(text) if text.galley.text() == "どの画面でも" => {
            let color = text.galley.job.sections[0].format.color;
            Some(text.override_text_color.unwrap_or(color))
        }
        _ => None,
    });
    assert_eq!(heading, Some(Color32::from_rgb(0xE6, 0xE8, 0xEE)));
}

// ---- H5: マウスの操作 ----

#[test]
fn h5_the_mouse_operations_are_listed_below_the_keys() {
    let mut fixture = Fixture::new("sw-h5");
    fixture.choose_shortcuts();

    // 列の位置は、場所の列 100 px、操作の列 190 px と、列の間 12 px
    let expected: Vec<Row> = MOUSE
        .iter()
        .map(|(place, operation, description)| {
            [(0, place), (112, operation), (314, description)]
                .into_iter()
                .filter(|(_, text)| !text.is_empty())
                .map(|(left, text)| (left, text.to_string()))
                .collect()
        })
        .collect();
    let rows = fixture.shortcut_rows();
    let start = rows
        .iter()
        .position(|row| *row == heading_row("マウスの操作"));
    assert!(start.is_some(), "見出しがある: {rows:?}");
    assert_eq!(rows[start.unwrap_or(0) + 1..], expected);
}

#[test]
fn the_window_is_690_px_wide_and_the_texts_wrap_within_628_px() {
    let mut fixture = Fixture::new("sw-wrap");
    fixture.choose_shortcuts();

    let window = fixture.shortcut_window_rect();
    assert!((window.width() - 690.0).abs() < 0.1, "{window:?}");
    let right = window.left() + BODY_LEFT + 628.0;
    for (text, rect) in fixture.shortcut_texts() {
        assert!(rect.right() <= right + 0.5, "{text}: {rect:?}");
    }
}

// ---- H1: 開き方と、開いたままの動き ----

#[test]
fn h1_space_and_ctrl_z_work_while_the_window_is_open() {
    let mut fixture = Fixture::new("sw-h1-keys");
    fixture.load_a();
    fixture.set_volume(-6.0);
    fixture.choose_shortcuts();
    assert_eq!(fixture.shortcut_window_count(), 1);
    assert!(!fixture.session().is_playing());

    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    assert!(fixture.session().is_playing());

    fixture.harness.key_press_modifiers(CTRL, Key::Z);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.volume(), 0.0);
    assert_eq!(fixture.shortcut_window_count(), 1);
}

#[test]
fn h1_the_menu_opens_one_window_brings_it_to_the_front_and_it_stays_after_new() {
    let mut fixture = Fixture::new("sw-h1-front");
    fixture.load_a();
    fixture.save_as("sw");
    fixture.choose_shortcuts();
    assert_eq!(fixture.shortcut_window_count(), 1);
    let front = fixture.harness.ctx.top_layer_id();

    fixture.click_menu("ヘルプ");
    fixture.press("バージョン情報");
    assert_ne!(
        fixture.harness.ctx.top_layer_id(),
        front,
        "前提: 後ろになる"
    );
    fixture.choose_shortcuts();
    assert_eq!(fixture.shortcut_window_count(), 1);
    assert_eq!(fixture.harness.ctx.top_layer_id(), front, "前に出る");

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.shortcut_window_count(), 1);
}
