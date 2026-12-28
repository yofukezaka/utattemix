//! 「オーディオ設定」と書き出しの画面の、名前を左、選ぶ欄を右に置く行のテスト (feature doc
//! `docs/superpowers/specs/2026-12-29-f213-dialog-label-order.md` の検証項目 D-1〜D-3、D-5)。 D-4 (説明のホバー) は
//! `export_hints.rs` の J18〜J20 が、名前と欄の両方に重ねて確かめる。
//!
//! 寸法の literal は、直す前の画面で測った値のうち、書体に依らないもの (ウィンドウの幅、欄の幅、縦の位置) だけを持つ。

use egui::accesskit::Role;
use egui::{Rect, pos2};
use vox_core::FakeOutput;

use super::audio::speakers;
use super::export::alone;
use super::*;
use crate::test_shapes::painted_shapes;

const AUDIO_TITLE: &str = "オーディオ設定";
const EXPORT_TITLE: &str = "MIX 音源を書き出す";
const AUDIO_ROWS: [&str; 3] = ["出力デバイス", "サンプルレート", "バッファサイズ"];
const EXPORT_ROWS: [&str; 4] = ["範囲", "サンプルレート", "ビット深度", "チャンネル"];

/// 名前と選ぶ欄の 1 行。
#[derive(Debug, Clone, PartialEq)]
struct Row {
    name: String,
    label: Rect,
    combo: Rect,
}

/// 題 `title` のウィンドウの中の、名前が `names` の行 (名前の上端の順)。
#[track_caller]
fn rows<State>(harness: &Harness<'_, State>, title: &str, names: &[&str]) -> Vec<Row> {
    let window = harness.get_by_role_and_label(Role::Window, title);
    let mut rows: Vec<Row> = window
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Label)
        .filter_map(|node| {
            let name = node_text(&node)?;
            if !names.contains(&name.as_str()) {
                return None;
            }
            let combo = window.children_recursive().find(|other| {
                let access = other.accesskit_node();
                access.role() == Role::ComboBox && access.label().as_deref() == Some(&name)
            })?;
            Some(Row {
                name,
                label: node.rect(),
                combo: combo.rect(),
            })
        })
        .collect();
    rows.sort_by(|a, b| a.label.top().total_cmp(&b.label.top()));
    rows
}

/// 題 `title` のウィンドウが現れる最初の描画まで、1 回ずつ描画を進める。
#[track_caller]
fn step_until_window<State>(harness: &mut Harness<'_, State>, title: &str) {
    for _ in 0..3 {
        harness.step();
        if harness
            .query_by_role_and_label(Role::Window, title)
            .is_some()
        {
            return;
        }
    }
    panic!("「{title}」のウィンドウが開かない");
}

/// D-1、D-2: 名前は欄の左で重ならず、行の順は変わらない。 欄の左端はそろい、最も長い名前と欄の間は部品の間の 8 px。
#[track_caller]
fn assert_names_left_of_the_boxes(rows: &[Row], names: &[&str], what: &str) {
    let found: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(found, names, "{what}: 行の順");

    for row in rows {
        let Row { name, label, combo } = row;
        assert!(
            label.right() <= combo.left(),
            "{what} の「{name}」: 名前は欄の左 {label:?} {combo:?}"
        );
        assert!(
            (label.center().y - combo.center().y).abs() <= 1.0,
            "{what} の「{name}」: 縦の中心 {label:?} {combo:?}"
        );
        assert!(
            label.height() < combo.height(),
            "{what} の「{name}」: 名前は 1 行 {label:?}"
        );
    }

    let lefts = |rect: fn(&Row) -> Rect| {
        let lefts = rows.iter().map(|row| rect(row).left());
        let min = lefts.clone().fold(f32::INFINITY, f32::min);
        let max = lefts.fold(f32::NEG_INFINITY, f32::max);
        max - min
    };
    assert!(
        lefts(|row| row.label) <= 0.5,
        "{what}: 名前は左寄せ {rows:?}"
    );
    assert!(
        lefts(|row| row.combo) <= 0.5,
        "{what}: 欄の左端がそろう {rows:?}"
    );

    let narrowest = rows
        .iter()
        .map(|row| row.combo.left() - row.label.right())
        .fold(f32::INFINITY, f32::min);
    assert!(
        (narrowest - 8.0).abs() <= 0.5,
        "{what}: 最も長い名前と欄の間 {narrowest} {rows:?}"
    );
}

#[test]
fn d1_d2_the_audio_names_are_left_of_the_boxes_from_the_first_draw() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("dr-audio", &fake, None);
    fixture.click_label("設定");
    let item = fixture.query_part(Role::Button, "オーディオ設定…");
    assert!(item.is_some(), "「オーディオ設定…」の項目がある");
    if let Some(item) = item {
        item.click();
    }
    step_until_window(&mut fixture.harness, AUDIO_TITLE);

    let first = rows(&fixture.harness, AUDIO_TITLE, &AUDIO_ROWS);
    assert_names_left_of_the_boxes(&first, &AUDIO_ROWS, "開いた最初の描画");
    fixture.harness.run_steps(5);
    assert_eq!(
        rows(&fixture.harness, AUDIO_TITLE, &AUDIO_ROWS),
        first,
        "後の描画で位置が動かない"
    );
}

#[test]
fn d1_d2_the_export_names_are_left_of_the_boxes_from_the_first_draw() {
    let mut fixture = Fixture::new("dr-export");
    fixture.load_short("歌ってみたボーカル", "v.wav");
    fixture.click_menu("ファイル");
    let item = fixture.menu_item("MIX 音源を書き出す…");
    assert!(item.is_some(), "「MIX 音源を書き出す…」の項目がある");
    if let Some(item) = item {
        item.click();
    }
    step_until_window(&mut fixture.harness, EXPORT_TITLE);

    let first = rows(&fixture.harness, EXPORT_TITLE, &EXPORT_ROWS);
    assert_names_left_of_the_boxes(&first, &EXPORT_ROWS, "開いた最初の描画");
    fixture.harness.run_steps(5);
    assert_eq!(
        rows(&fixture.harness, EXPORT_TITLE, &EXPORT_ROWS),
        first,
        "後の描画で位置が動かない"
    );
}

#[track_caller]
fn assert_near(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 0.1,
        "{what}: {actual} は {expected} のはず"
    );
}

/// 直す前に測った、注意の文の有無ごとの書き出しの画面の縦の位置。
struct Positions {
    refusal: &'static [&'static str],
    window_top: f32,
    window_bottom: f32,
    combo_tops: [f32; 4],
    dither_top: f32,
    button_top: f32,
}

/// D-3: 書き出しの画面の、欄の幅、ウィンドウの大きさ、ディザのチェックボックス、注意の文、ボタンの位置は、直す前と同じ。
/// 行は中身の幅 480 px (左端は 460) に収まる。
#[test]
fn d3_the_export_window_keeps_its_size_and_positions() {
    let cases = [
        Positions {
            refusal: &[],
            window_top: 244.0,
            window_bottom: 555.3,
            combo_tops: [306.3, 342.3, 378.3, 414.3],
            dither_top: 450.3,
            button_top: 498.3,
        },
        Positions {
            refusal: &["理由"],
            window_top: 233.0,
            window_bottom: 567.3,
            combo_tops: [295.3, 331.3, 367.3, 403.3],
            dither_top: 439.3,
            button_top: 510.3,
        },
    ];
    for Positions {
        refusal,
        window_top,
        window_bottom,
        combo_tops,
        dither_top,
        button_top,
    } in cases
    {
        let harness = alone(refusal, true);
        let window = harness
            .get_by_role_and_label(Role::Window, EXPORT_TITLE)
            .rect();
        assert_near(window.left(), 435.0, "ウィンドウの左");
        assert_near(window.right(), 965.0, "ウィンドウの右");
        assert_near(window.top(), window_top, "ウィンドウの上");
        assert_near(window.bottom(), window_bottom, "ウィンドウの下");

        let rows = rows(&harness, EXPORT_TITLE, &EXPORT_ROWS);
        assert_eq!(rows.len(), 4, "4 行");
        for (row, top) in rows.iter().zip(combo_tops) {
            assert_near(row.combo.width(), 280.0, &row.name);
            assert_near(row.combo.height(), 32.0, &row.name);
            assert_near(row.combo.top(), top, &row.name);
            assert_near(row.label.left(), 460.0, &row.name);
            assert!(
                row.combo.right() <= 940.0,
                "「{}」は中身の幅に収まる {:?}",
                row.name,
                row.combo
            );
        }

        let dither = harness
            .get_by_role_and_label(Role::CheckBox, "小さな音のざらつきを抑える（ディザ）")
            .rect();
        assert_eq!(dither.min.x.round(), 460.0, "ディザの左");
        assert_near(dither.top(), dither_top, "ディザの上");
        assert_near(dither.height(), 24.0, "ディザの高さ");

        for text in refusal {
            let notice = harness.get_by_role_and_label(Role::Label, text).rect();
            assert_eq!(notice.min, pos2(460.0, 467.0), "注意の文の位置");
        }

        let export = harness
            .get_by_role_and_label(Role::Button, "書き出す…")
            .rect();
        assert_near(export.left(), 460.0, "書き出すの左");
        assert_near(export.top(), button_top, "書き出すの上");
        let close = harness.get_by_role_and_label(Role::Button, "閉じる").rect();
        assert_near(close.top(), button_top, "閉じるの上");
    }
}

/// D-3: オーディオ設定の画面の、欄の幅と行の縦の位置 (行の間は 4 px)、ウィンドウの高さは、直す前と同じ。
#[test]
fn d3_the_audio_window_keeps_its_box_width_and_row_positions() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("dr-audio-size", &fake, None);
    fixture.click_label("設定");
    fixture.press("オーディオ設定…");
    fixture.settle();

    let window = fixture
        .harness
        .get_by_role_and_label(Role::Window, AUDIO_TITLE)
        .rect();
    assert_near(window.top(), 405.0, "ウィンドウの上");
    assert_near(window.bottom(), 596.3, "ウィンドウの下");
    let rows = rows(&fixture.harness, AUDIO_TITLE, &AUDIO_ROWS);
    assert_eq!(rows.len(), 3, "3 行");
    for (row, top) in rows.iter().zip([467.3, 503.3, 539.3]) {
        assert_near(row.combo.width(), 280.0, &row.name);
        assert_near(row.combo.height(), 32.0, &row.name);
        assert_near(row.combo.top(), top, &row.name);
    }
}

/// D-5: 読み上げの名前で、欄を 1 つずつ取れる。
#[test]
fn d5_each_box_is_named_after_its_row() {
    let export = alone(&[], true);
    let fake = FakeOutput::new(vec![speakers()]);
    let mut audio = Fixture::with_audio("dr-names", &fake, None);
    audio.click_label("設定");
    audio.press("オーディオ設定…");
    audio.settle();

    let count = |window: egui_kittest::Node<'_>, name: &str| {
        window
            .children_recursive()
            .filter(|node| {
                let access = node.accesskit_node();
                access.role() == Role::ComboBox && access.label().as_deref() == Some(name)
            })
            .count()
    };
    for name in EXPORT_ROWS {
        let window = export.get_by_role_and_label(Role::Window, EXPORT_TITLE);
        assert_eq!(count(window, name), 1, "{name}");
    }
    for name in AUDIO_ROWS {
        let window = audio
            .harness
            .get_by_role_and_label(Role::Window, AUDIO_TITLE);
        assert_eq!(count(window, name), 1, "{name}");
    }
}

/// 文 `text` を描いた最初の字の不透明度。 字の色を描くときに決める文は、`fallback_color` を見る。
#[track_caller]
fn text_alpha<State>(harness: &Harness<'_, State>, text: &str) -> u8 {
    let alpha = painted_shapes(harness).into_iter().find_map(|shape| {
        let Shape::Text(shape) = shape else {
            return None;
        };
        if shape.galley.text() != text {
            return None;
        }
        let vertex = shape
            .galley
            .rows
            .first()?
            .row
            .visuals
            .mesh
            .vertices
            .first()?;
        let color = match shape.override_text_color {
            Some(color) => color,
            None if vertex.color == Color32::PLACEHOLDER => shape.fallback_color,
            None => vertex.color,
        };
        Some(color.a())
    });
    assert!(alpha.is_some(), "「{text}」を描いている");
    alpha.unwrap_or_default()
}

/// D-5: 画面の全体が押せない間は、名前も欄も無効の薄さ (半分の不透明度) で描く。
#[test]
fn d5_a_disabled_window_dims_both_the_names_and_the_boxes() {
    // (行の名前, 欄に選ばれている文)
    let rows_text = [
        ("範囲", "曲全体"),
        ("サンプルレート", "最初のトラックの音源に合わせる"),
        ("ビット深度", "24 bit"),
        ("チャンネル", "ステレオ"),
    ];
    for (enabled, expected) in [(true, 255), (false, 127)] {
        let harness = alone(&[], enabled);
        for (name, selected) in rows_text {
            for role in [Role::Label, Role::ComboBox] {
                let window = harness.get_by_role_and_label(Role::Window, EXPORT_TITLE);
                let disabled = window.children_recursive().find_map(|node| {
                    let access = node.accesskit_node();
                    let found =
                        access.role() == role && (node_text(&node).as_deref() == Some(name));
                    found.then(|| access.is_disabled())
                });
                assert_eq!(disabled, Some(!enabled), "{name} の {role:?} {enabled}");
            }
            for text in [name, selected] {
                let alpha = text_alpha(&harness, text);
                assert!(
                    alpha.abs_diff(expected) <= 1,
                    "「{text}」の不透明度 {alpha} は {expected} のはず ({enabled})"
                );
            }
        }
    }
}
