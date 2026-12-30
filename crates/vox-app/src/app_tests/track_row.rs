//! トラック一覧の行 (feature doc f209 の `## 検証項目`) の、最上段、トラック名、`MUTE`、`SOLO`、音量。
//!
//! 期待値は design doc の literal。 一覧の幅は、指定がなければ既定の 200 px。

use egui::accesskit::{Role, Toggled};
use egui::epaint::TextShape;
use egui::{CornerRadius, Key, Rect, Stroke, pos2};
use vox_core::{Command, FakeOutput};

use super::audio::{read_left, speakers};
use super::slider_focus::key_event;
use super::*;
use crate::test_shapes::{near, small_texts, text_style};
use crate::vocal_editor::vocal_editor_target;

const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEE);
const WEAK_TEXT: Color32 = Color32::from_rgb(0x9A, 0xA1, 0xB2);
const MISSING: Color32 = Color32::from_rgb(230, 120, 100);
const OFF: Color32 = Color32::from_rgb(0x2A, 0x2F, 0x3A);
const OFF_HOVERED: Color32 = Color32::from_rgb(0x32, 0x37, 0x44);
const OFF_PRESSED: Color32 = Color32::from_rgb(0x3A, 0x40, 0x50);
const ON: Color32 = Color32::from_rgb(0xFF, 0x9F, 0x45);
const ON_HOVERED: Color32 = Color32::from_rgb(0xFF, 0xB2, 0x6A);
const ON_PRESSED: Color32 = Color32::from_rgb(0xE0, 0x86, 0x30);
const ON_INK: Color32 = Color32::from_rgb(0x14, 0x16, 0x1B);
const WHITE_FRAME: Stroke = Stroke {
    width: 1.0,
    color: Color32::WHITE,
};
const MISSING_REASON_HEAD: &str = "音源が見つからないか、読み込めません";

/// 長い名前のトラックを作るファイル名。
const LONG_NAME: &str = "a rather long track name";

impl Fixture {
    /// `items` の役割で 1 秒の無音を順に読み込み (`t0`、`t1`、…)、表示の高さ 400 px にする。
    fn row_scene(label: &str, items: &[&str]) -> Fixture {
        let mut fixture = Fixture::new(label);
        for (index, item) in items.iter().enumerate() {
            fixture.row_load(item, &format!("t{index}"));
        }
        fixture.calibrate_default(Some(1000.0));
        fixture
    }

    /// 名前が `name` の 1 秒の無音を、役割 `item` で読み込む。
    fn row_load(&mut self, item: &str, name: &str) {
        let path = self.tmp.write(&format!("{name}.wav"), &silent_wav(1, &[]));
        self.start_load(item, &path);
        self.wait_jobs();
        self.settle();
        self.harness.run();
    }

    fn list(&self) -> Rect {
        must(self.app().layout().track_list, "track_list")
    }

    fn row_top(&self, index: usize) -> f32 {
        self.app().layout().track_list_row_tops[index]
    }

    /// `index` 行目の、行の左端と上端から `(x, y)` の位置。
    fn row_pos(&self, index: usize, x: f32, y: f32) -> Pos2 {
        pos2(self.list().left() + x, self.row_top(index) + y)
    }

    fn row_rect(&self, index: usize, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.row_pos(index, x0, y0), self.row_pos(index, x1, y1))
    }

    /// `index` 行目の文のうち、`text` のもの。
    fn row_texts(&self, index: usize, text: &str) -> Vec<TextShape> {
        let list = self.list();
        let top = self.row_top(index);
        let height = self.strip_heights()[index];
        let row = Rect::from_min_size(pos2(list.left(), top), vec2(list.width(), height));
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(shape)
                    if shape.galley.text() == text && row.contains(text_rect(&shape).center()) =>
                {
                    Some(shape)
                }
                _ => None,
            })
            .collect()
    }

    /// `index` 行目の文 `text` (ちょうど 1 つ)。
    #[track_caller]
    fn row_text(&self, index: usize, text: &str) -> TextShape {
        let found = self.row_texts(index, text);
        assert_eq!(found.len(), 1, "{index} 行目の「{text}」");
        found[0].clone()
    }

    /// 各行の最上段に出ている種類の表記。
    fn row_kinds(&self) -> Vec<String> {
        let list = self.list();
        let tops = self.app().layout().track_list_row_tops.clone();
        tops.iter()
            .map(|top| {
                let found: Vec<String> = self
                    .shapes()
                    .into_iter()
                    .filter_map(|shape| match shape {
                        Shape::Text(text) => {
                            let rect = text_rect(&text);
                            (list.x_range().contains(rect.center().x)
                                && (rect.center().y - top - 11.0).abs() <= 1.0)
                                .then(|| text.galley.text().to_string())
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(found.len(), 1, "最上段の文 (行の上端 {top}): {found:?}");
                found[0].clone()
            })
            .collect()
    }

    /// `index` 行目の、アイコンの範囲 (左端から 12〜20 px、上端から 7〜15 px) の `WEAK_TEXT` の線を、行の左上からの
    /// 位置にしたもの。
    fn row_icon(&self, index: usize) -> Vec<[Pos2; 2]> {
        let area = self.row_rect(index, 11.0, 6.0, 21.0, 16.0);
        let origin = self.row_pos(index, 0.0, 0.0).to_vec2();
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::LineSegment { points, stroke }
                    if stroke.color == WEAK_TEXT
                        && stroke.width == 1.0
                        && area.contains(points[0])
                        && area.contains(points[1]) =>
                {
                    Some([points[0] - origin, points[1] - origin])
                }
                _ => None,
            })
            .collect()
    }

    /// `rect` に描いた四角の (塗り, 枠, 角)。
    fn frames_at(&self, rect: Rect) -> Vec<(Color32, Stroke, CornerRadius)> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(shape) if near(shape.rect, rect) => {
                    let stroke = if shape.stroke.width > 0.0 && shape.stroke.color.a() > 0 {
                        shape.stroke
                    } else {
                        Stroke::NONE
                    };
                    Some((shape.fill, stroke, shape.corner_radius))
                }
                _ => None,
            })
            .collect()
    }

    /// 一覧の幅を `width` にして描き直す。
    fn set_list_width(&mut self, width: f32) {
        let side = must(self.app().layout().side_pane, "side_pane").width();
        self.harness.state_mut().set_pane_widths(width, side);
        self.harness.run();
        assert_eq!(self.list().width(), width, "一覧の幅");
    }

    /// ポインターを `pos` に置いて止め、ツールチップが出るまで描く。 出ている 12 px の文を返し、ポインターを外す。
    fn row_hover(&mut self, pos: Pos2) -> Vec<String> {
        self.harness.remove_cursor();
        self.harness.run();
        self.harness.hover_at(pos);
        for _ in 0..30 {
            self.harness.step();
        }
        let texts = small_texts(&self.harness);
        self.harness.remove_cursor();
        self.harness.run();
        texts
    }

    /// `index` 行目のトラック (表示の順)。
    fn row_track(&self, index: usize) -> Arc<vox_core::Track> {
        let id = self.app().layout().track_rows[index].0;
        let tracks = self.session().document().tracks();
        Arc::clone(tracks.iter().find(|track| track.id == id).unwrap())
    }

    fn row_click(&mut self, index: usize, x: f32, y: f32) {
        let pos = self.row_pos(index, x, y);
        self.click_at(pos);
    }

    fn click_and_leave(&mut self, pos: Pos2) {
        self.click_at(pos);
        self.harness.remove_cursor();
        self.harness.run();
    }

    #[track_caller]
    fn list_button<'a>(&'a self, name: &'a str) -> egui_kittest::Node<'a> {
        let node = self.harness.query_by_role_and_label(Role::Button, name);
        assert!(node.is_some(), "「{name}」のボタンがある");
        node.unwrap()
    }

    fn has_list_button(&self, name: &str) -> bool {
        self.harness
            .query_by_role_and_label(Role::Button, name)
            .is_some()
    }

    fn list_toggled(&self, name: &str) -> Option<Toggled> {
        self.list_button(name).accesskit_node().toggled()
    }

    /// 左の列で、縮小している行 (高さ 44 px) の番号。
    fn collapsed_rows(&self) -> Vec<usize> {
        self.strip_heights()
            .iter()
            .enumerate()
            .filter_map(|(index, height)| (*height == 44.0).then_some(index))
            .collect()
    }
}

/// 文を描いた範囲。
fn text_rect(shape: &TextShape) -> Rect {
    shape.galley.rect.translate(shape.pos.to_vec2())
}

#[track_caller]
fn assert_near(actual: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: {actual} は {expected} のはず"
    );
}

// ---- T1: 各部分の位置、色、大きさ ----

#[test]
fn t1_each_part_of_a_row_is_at_its_place_expanded_and_collapsed() {
    let mut fixture = Fixture::row_scene(
        "f209-parts",
        &[
            "カラオケ音源",
            "オリジナル音源",
            "オリジナルボーカル",
            "歌ってみたボーカル",
        ],
    );
    let expected = [
        ("KARAOKE", "t0"),
        ("VOCAL 01", "t3"),
        ("ORIGINAL", "t1"),
        ("ORIGINAL VOCAL", "t2"),
    ];
    assert_eq!(fixture.row_kinds(), expected.map(|(kind, _)| kind));
    // オリジナル (読み込みの 2・3 本目) はミュートして加わる。 どの行も MUTE がオフの見た目を確かめる
    for index in [1, 2] {
        let track = fixture.track_id(index);
        assert!(
            fixture
                .session_mut()
                .apply(Command::SetMute { track, on: false })
        );
    }
    fixture.harness.run();
    for collapsed in [false, true] {
        if collapsed {
            for index in 0..4 {
                fixture.toggle_collapsed_row(index);
            }
        }
        let height = if collapsed { 44.0 } else { 96.0 };
        assert_eq!(fixture.strip_heights(), [height; 4]);
        for (index, (kind, name)) in expected.into_iter().enumerate() {
            let what = format!("{kind} (縮小: {collapsed})");
            let list = fixture.list();
            let top = fixture.row_top(index);

            let minus = [pos2(12.0, 11.0), pos2(20.0, 11.0)];
            let plus = [pos2(16.0, 7.0), pos2(16.0, 15.0)];
            let icon = fixture.row_icon(index);
            if collapsed {
                assert_eq!(icon, [minus, plus], "{what}: ＋");
            } else {
                assert_eq!(icon, [minus], "{what}: −");
            }

            let kind_text = fixture.row_text(index, kind);
            let kind_rect = text_rect(&kind_text);
            assert_near(kind_rect.right(), list.right() - 10.0, 0.5, &what);
            assert_near(kind_rect.center().y, top + 11.0, 0.5, &what);
            assert_eq!(text_style(&kind_text), (12.0, WEAK_TEXT), "{what}");

            let name_text = fixture.row_text(index, name);
            let name_rect = text_rect(&name_text);
            assert_near(name_rect.left(), list.left() + 12.0, 0.5, &what);
            assert_near(name_rect.center().y, top + 29.5, 1.0, &what);
            assert_eq!(text_style(&name_text), (14.0, TEXT), "{what}");

            for (label, x0, x1) in [("MUTE", 12.0, 97.0), ("SOLO", 105.0, 190.0)] {
                if collapsed {
                    assert_eq!(fixture.row_texts(index, label).len(), 0, "{what}: {label}");
                    continue;
                }
                let rect = fixture.row_rect(index, x0, 44.0, x1, 64.0);
                assert_eq!(
                    fixture.frames_at(rect),
                    [(OFF, Stroke::NONE, CornerRadius::same(10))],
                    "{what}: {label}"
                );
                let text = fixture.row_text(index, label);
                let center = text_rect(&text).center();
                assert_near(center.x, rect.center().x, 0.5, &what);
                assert_near(center.y, rect.center().y, 0.5, &what);
                assert_eq!(text_style(&text), (12.0, TEXT), "{what}: {label}");
            }
        }
    }
}

#[test]
fn t1_a_hidden_track_has_a_weak_name() {
    let mut fixture = Fixture::row_scene("f209-hidden", &["歌ってみたボーカル"]);
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetVisible {
        track: id,
        visible: false,
    });
    fixture.harness.run();
    assert_eq!(text_style(&fixture.row_text(0, "t0")), (14.0, WEAK_TEXT));
}

impl Fixture {
    /// `index` 行目の最上段を押して、縮小と展開を切り替える。
    fn toggle_collapsed_row(&mut self, index: usize) {
        let pos = self.row_pos(index, 100.0, 11.0);
        self.click_and_leave(pos);
    }
}

// ---- T2: 番号 ----

#[test]
fn t2_vocal_numbers_are_reassigned_after_load_delete_and_undo() {
    let mut fixture = Fixture::row_scene("f209-numbers", &["歌ってみたボーカル"]);
    assert_eq!(fixture.row_kinds(), ["VOCAL 01"]);
    for (item, name) in [
        ("カラオケ音源", "t1"),
        ("歌ってみたボーカル", "t2"),
        ("歌ってみたボーカル", "t3"),
    ] {
        fixture.row_load(item, name);
    }
    let numbered = ["KARAOKE", "VOCAL 01", "VOCAL 02", "VOCAL 03"];
    assert_eq!(fixture.row_kinds(), numbered);

    // 非表示のトラックも数える
    let id = fixture.row_track(2).id;
    fixture.session_mut().apply(Command::SetVisible {
        track: id,
        visible: false,
    });
    fixture.harness.run();
    assert_eq!(fixture.row_kinds(), numbered);

    fixture.click_row(2);
    fixture.track_menu("トラックを削除");
    assert_eq!(fixture.row_kinds(), ["KARAOKE", "VOCAL 01", "VOCAL 02"]);
    fixture.edit_menu("元に戻す");
    assert_eq!(fixture.row_kinds(), numbered);
}

#[test]
fn t2_a_missing_track_is_counted() {
    let (fixture, _, _) = super::project::s14("f209-missing-number", None);
    assert_eq!(fixture.row_kinds(), ["VOCAL 01", "VOCAL 02"]);
}

// ---- T3: 省略と `参照切れ` ----

/// 文 `text` が省かれているか (`row` 行目のもの)。
#[track_caller]
fn elided(fixture: &Fixture, row: usize, text: &str) -> bool {
    fixture.row_text(row, text).galley.elided
}

#[test]
fn t3_a_name_is_elided_and_has_a_hover_text_only_when_it_does_not_fit() {
    let mut fixture = Fixture::new("f209-long-name");
    fixture.row_load("歌ってみたボーカル", LONG_NAME);
    fixture.calibrate_default(Some(1000.0));
    fixture.set_list_width(480.0);
    let width = text_rect(&fixture.row_text(0, LONG_NAME)).width();
    // 中身の幅は一覧の幅から 22 px (左 12 px と右 10 px)
    let fits = (width + 22.0).ceil();
    assert!(fits - 2.0 > 120.0, "名前が短すぎる: {width}");
    for collapsed in [false, true] {
        if collapsed {
            fixture.toggle_collapsed_row(0);
        }
        for (list_width, is_elided) in [(fits, false), (fits - 2.0, true)] {
            fixture.set_list_width(list_width);
            let what = format!("幅 {list_width} (縮小: {collapsed})");
            assert_eq!(elided(&fixture, 0, LONG_NAME), is_elided, "{what}");
            let pos = text_rect(&fixture.row_text(0, LONG_NAME)).center();
            let hovered = fixture.row_hover(pos);
            assert_eq!(
                hovered.iter().any(|text| text == LONG_NAME),
                is_elided,
                "{what}: {hovered:?}"
            );
        }
    }
}

#[test]
fn t3_a_kind_is_elided_and_has_a_hover_text_only_when_it_does_not_fit() {
    const KIND: &str = "ORIGINAL VOCAL";
    let mut fixture = Fixture::row_scene("f209-long-kind", &["オリジナルボーカル"]);
    fixture.set_list_width(480.0);
    let width = text_rect(&fixture.row_text(0, KIND)).width();
    // アイコンの右端 (20 px) から 8 px 空け、右は 10 px
    let fits = (width + 38.0).ceil();
    assert!(fits - 2.0 > 120.0, "種類が短すぎる: {width}");
    for collapsed in [false, true] {
        if collapsed {
            fixture.toggle_collapsed_row(0);
        }
        for (list_width, is_elided) in [(fits, false), (fits - 2.0, true), (120.0, true)] {
            fixture.set_list_width(list_width);
            let what = format!("幅 {list_width} (縮小: {collapsed})");
            assert_eq!(elided(&fixture, 0, KIND), is_elided, "{what}");
            let rect = text_rect(&fixture.row_text(0, KIND));
            assert!(
                rect.left() >= fixture.list().left() + 28.0 - 0.1,
                "{what}: アイコンとの間 {rect:?}"
            );
            // ラベルの 1 つに、省いたときだけツールチップが加わる
            let hovered = fixture.row_hover(rect.center());
            assert_eq!(
                hovered.iter().filter(|text| *text == KIND).count(),
                1 + usize::from(is_elided),
                "{what}: {hovered:?}"
            );
        }
    }
}

#[test]
fn t3_the_missing_mark_stays_whole_on_the_left_of_the_name() {
    let mut fixture = Fixture::new("f209-missing-mark");
    let source = fixture.tmp.write(&format!("{LONG_NAME}.wav"), &l1_wav());
    let project = super::project::make_project(fixture.tmp.path(), "gone", &[&source], &[]);
    std::fs::remove_file(&source).unwrap();
    fixture.open_dir(&project);
    for collapsed in [false, true] {
        if collapsed {
            fixture.toggle_collapsed_row(0);
        }
        fixture.set_list_width(120.0);
        let what = format!("縮小: {collapsed}");
        let list = fixture.list();
        let top = fixture.row_top(0);

        let mark = fixture.row_text(0, "参照切れ");
        assert!(!mark.galley.elided, "{what}: 参照切れは省かない");
        assert_eq!(text_style(&mark), (14.0, MISSING), "{what}");
        let mark_rect = text_rect(&mark);
        assert_near(mark_rect.left(), list.left() + 12.0, 0.5, &what);
        assert_near(mark_rect.center().y, top + 29.5, 1.0, &what);

        let name = fixture.row_text(0, LONG_NAME);
        assert!(name.galley.elided, "{what}: 名前を省く");
        assert_near(text_rect(&name).left(), mark_rect.right() + 8.0, 0.5, &what);
        assert!(
            text_rect(&name).right() <= list.right() - 10.0 + 0.5,
            "{what}"
        );

        let hovered = fixture.row_hover(mark_rect.center());
        assert!(
            hovered
                .iter()
                .any(|text| text.starts_with(MISSING_REASON_HEAD)),
            "{what}: {hovered:?}"
        );
    }
}

// ---- T4: `MUTE` と `SOLO` の色 ----

#[test]
fn t4_mute_and_solo_are_painted_by_their_state() {
    let mut fixture = Fixture::row_scene("f209-colors", &["歌ってみたボーカル"]);
    for (label, spoken, x0, x1) in [
        ("MUTE", "「t0」をミュート", 12.0, 97.0),
        ("SOLO", "「t0」をソロ", 105.0, 190.0),
    ] {
        for on in [false, true] {
            let what = |state: &str| format!("{label} {state} (オン: {on})");
            let rect = fixture.row_rect(0, x0, 44.0, x1, 64.0);
            if on {
                fixture.click_and_leave(rect.center());
            }
            let (normal, hovered, pressed, ink) = if on {
                (ON, ON_HOVERED, ON_PRESSED, ON_INK)
            } else {
                (OFF, OFF_HOVERED, OFF_PRESSED, TEXT)
            };
            let radius = CornerRadius::same(10);
            let look = |fixture: &Fixture| fixture.frames_at(rect);
            let inked = |fixture: &Fixture| text_style(&fixture.row_text(0, label));

            assert_eq!(
                look(&fixture),
                [(normal, Stroke::NONE, radius)],
                "{}",
                what("通常")
            );
            assert_eq!(inked(&fixture), (12.0, ink), "{}", what("通常の文字"));

            fixture.hover(rect.center());
            assert_eq!(
                look(&fixture),
                [(hovered, Stroke::NONE, radius)],
                "{}",
                what("ホバー")
            );
            assert_eq!(inked(&fixture), (12.0, ink), "{}", what("ホバーの文字"));

            fixture.harness.drag_at(rect.center());
            fixture.harness.run();
            assert_eq!(
                look(&fixture),
                [(pressed, WHITE_FRAME, radius)],
                "{}",
                what("押下")
            );
            assert_eq!(inked(&fixture), (12.0, ink), "{}", what("押下の文字"));
            // 部品の外で離して、切り替えない
            let outside = fixture.row_pos(0, 500.0, 54.0);
            fixture.harness.hover_at(outside);
            fixture.harness.drop_at(outside);
            fixture.harness.run();
            fixture.harness.remove_cursor();
            fixture.harness.run();

            fixture.list_button(spoken).focus();
            fixture.harness.run();
            assert_eq!(
                look(&fixture),
                [(pressed, WHITE_FRAME, radius)],
                "{}",
                what("フォーカス")
            );
            assert_eq!(inked(&fixture), (12.0, ink), "{}", what("フォーカスの文字"));
            fixture.harness.key_press(egui::Key::Escape);
            fixture.harness.run();
            assert_eq!(
                look(&fixture),
                [(normal, Stroke::NONE, radius)],
                "{}",
                what("戻る")
            );
        }
        // 次の部品のために、オフに戻す
        let center = fixture.row_rect(0, x0, 44.0, x1, 64.0).center();
        fixture.click_and_leave(center);
    }
}

// ---- T5: 切り替えと「元に戻す」 ----

#[test]
fn t5_a_click_toggles_mute_and_solo_and_one_undo_reverts_it() {
    let mut fixture =
        Fixture::row_scene("f209-toggle", &["歌ってみたボーカル", "歌ってみたボーカル"]);
    let states = |fixture: &Fixture| {
        [0, 1].map(|index| {
            let track = fixture.row_track(index);
            (track.mute, track.solo)
        })
    };
    assert_eq!(states(&fixture), [(false, false); 2]);
    for name in [
        "「t0」をミュート",
        "「t0」をソロ",
        "「t1」をミュート",
        "「t1」をソロ",
    ] {
        assert_eq!(fixture.list_toggled(name), Some(Toggled::False), "{name}");
    }
    let history = fixture.history();

    fixture.row_click(0, 54.0, 54.0);
    assert_eq!(states(&fixture), [(true, false), (false, false)]);
    assert_eq!(fixture.history(), history + 1);
    fixture.row_click(0, 147.0, 54.0);
    assert_eq!(states(&fixture), [(true, true), (false, false)]);
    assert_eq!(fixture.history(), history + 2);
    assert_eq!(
        fixture.list_toggled("「t0」をミュート"),
        Some(Toggled::True)
    );
    assert_eq!(fixture.list_toggled("「t0」をソロ"), Some(Toggled::True));

    fixture.ctrl_z();
    assert_eq!(states(&fixture), [(true, false), (false, false)]);
    fixture.ctrl_z();
    assert_eq!(states(&fixture), [(false, false); 2]);
    assert_eq!(fixture.history(), history);

    // オンのまま、もう 1 回押すとオフになる
    fixture.row_click(1, 54.0, 54.0);
    fixture.row_click(1, 54.0, 54.0);
    assert_eq!(states(&fixture), [(false, false); 2]);
    assert_eq!(fixture.history(), history + 2);
}

#[test]
fn t5_the_list_and_the_detail_pane_show_the_same_values() {
    let mut fixture = Fixture::row_scene("f209-detail", &["歌ってみたボーカル"]);
    fixture.click_row(0);
    fixture.show_detail();
    let checked = |fixture: &Fixture, name: &str| {
        fixture
            .harness
            .get_by_role_and_label(Role::CheckBox, name)
            .accesskit_node()
            .toggled()
    };
    fixture.row_click(0, 54.0, 54.0);
    assert_eq!(checked(&fixture, "ミュート"), Some(Toggled::True));
    fixture.row_click(0, 147.0, 54.0);
    assert_eq!(checked(&fixture, "ソロ"), Some(Toggled::True));
    fixture.click_checkbox("ミュート");
    assert_eq!(
        fixture.list_toggled("「t0」をミュート"),
        Some(Toggled::False)
    );
    fixture.click_checkbox("ソロ");
    assert_eq!(fixture.list_toggled("「t0」をソロ"), Some(Toggled::False));
}

#[test]
fn t5_mute_and_solo_change_the_tracks_that_sound() {
    let fake = FakeOutput::new(vec![speakers()]);
    let mut fixture = Fixture::with_audio("f209-sound", &fake, None);
    for (name, value) in [("low", 8000), ("high", 16000)] {
        let path = fixture.tmp.write(
            &format!("{name}.wav"),
            &wav_pcm16(1, 48000, &vec![value; 48000]),
        );
        fixture.load(&path);
    }
    fixture.calibrate_default(Some(1000.0));
    fixture.session_mut().play();
    fixture.settle();
    // 音量の変化は少しずつ反映されるので、後のフレームを調べる
    let heard = |fake: &FakeOutput| read_left(fake, 4800)[4799];
    assert_eq!(heard(&fake), 0.732_421_9, "両方");

    // 再生中は描画が続くので、回数を決めて進める
    let press = |fixture: &mut Fixture, x: f32| {
        let pos = fixture.row_pos(0, x, 54.0);
        fixture.click_in_one_frame(pos);
        fixture.harness.run_steps(3);
    };
    press(&mut fixture, 54.0);
    assert_eq!(heard(&fake), 0.48828125, "low をミュート");
    press(&mut fixture, 54.0);
    press(&mut fixture, 147.0);
    assert_eq!(heard(&fake), 0.244_140_63, "low をソロ");
}

#[test]
fn t5_an_input_in_the_detail_pane_is_committed_first() {
    let mut fixture = Fixture::row_scene("f209-commit", &["歌ってみたボーカル"]);
    fixture.click_row(0);
    fixture.show_detail();
    let history = fixture.history();
    fixture.replace_text("名前", "renamed");
    assert_eq!(fixture.track_at(0).name, "t0", "まだ確定していない");

    fixture.row_click(0, 54.0, 54.0);
    assert_eq!(fixture.track_at(0).name, "renamed");
    assert!(fixture.track_at(0).mute);
    assert_eq!(fixture.history(), history + 2);
    // 名前が先に確定したので、1 回戻すとミュートだけが戻る
    fixture.ctrl_z();
    assert!(!fixture.track_at(0).mute);
    assert_eq!(fixture.track_at(0).name, "renamed");
}

#[test]
fn t5_mute_and_solo_work_on_hidden_and_missing_tracks() {
    let mut fixture = Fixture::row_scene("f209-hidden-buttons", &["歌ってみたボーカル"]);
    let id = fixture.track_id(0);
    fixture.session_mut().apply(Command::SetVisible {
        track: id,
        visible: false,
    });
    fixture.harness.run();
    fixture.row_click(0, 54.0, 54.0);
    fixture.row_click(0, 147.0, 54.0);
    assert!(
        fixture.track_at(0).mute && fixture.track_at(0).solo,
        "非表示"
    );

    let (mut fixture, _, _) = super::project::s14("f209-missing-buttons", None);
    fixture.row_click(0, 54.0, 54.0);
    fixture.row_click(0, 147.0, 54.0);
    let track = fixture.row_track(0);
    assert!(track.mute && track.solo, "参照切れ");
}

// ---- T9: 最上段の押せる範囲 ----

#[test]
fn t9_the_header_toggles_the_row_within_its_range() {
    let mut fixture = Fixture::row_scene(
        "f209-header",
        &[
            "歌ってみたボーカル",
            "歌ってみたボーカル",
            "歌ってみたボーカル",
        ],
    );
    let right = fixture.list().width();
    // (x, y, 切り替わるか)
    for (x, y, toggles) in [
        (100.0, 18.5, true),
        (100.0, 19.5, false),
        (1.0, 11.0, true),
        (right - 6.5, 11.0, true),
        (right - 5.5, 11.0, false),
        (16.0, 11.0, true),
    ] {
        let pos = fixture.row_pos(0, x, y);
        fixture.click_and_leave(pos);
        let expected: &[usize] = if toggles { &[0] } else { &[] };
        assert_eq!(fixture.collapsed_rows(), expected, "({x}, {y})");
        if toggles {
            fixture.toggle_collapsed_row(0);
        }
    }
    assert_eq!(fixture.collapsed_rows(), Vec::<usize>::new());
}

#[test]
fn t9_the_header_toggles_by_the_keyboard_and_the_screen_reader() {
    let mut fixture = Fixture::row_scene("f209-header-keys", &["歌ってみたボーカル"]);
    fixture.list_button("「t0」を縮小").focus();
    fixture.harness.run();
    assert_eq!(
        fixture.frames_at(fixture.row_rect(0, 0.0, 0.0, 194.0, 19.0)),
        [(Color32::TRANSPARENT, WHITE_FRAME, CornerRadius::ZERO)],
        "フォーカスの白い枠"
    );
    fixture.harness.key_press(egui::Key::Enter);
    fixture.harness.run();
    assert_eq!(fixture.collapsed_rows(), [0]);
    assert!(!fixture.has_list_button("「t0」を縮小"));

    fixture.list_button("「t0」を展開").click_accesskit();
    fixture.harness.run();
    assert_eq!(fixture.collapsed_rows(), Vec::<usize>::new());
    fixture.list_button("「t0」を縮小").click_accesskit();
    fixture.harness.run();
    assert_eq!(fixture.collapsed_rows(), [0]);
}

#[test]
fn t9_a_collapsed_row_has_no_mute_or_solo() {
    let mut fixture = Fixture::row_scene(
        "f209-collapsed",
        &["歌ってみたボーカル", "歌ってみたボーカル"],
    );
    fixture.toggle_collapsed_row(0);
    assert!(!fixture.has_list_button("「t0」をミュート"));
    assert!(!fixture.has_list_button("「t0」をソロ"));
    assert!(fixture.has_list_button("「t1」をミュート"));
    // 縮小した行の `MUTE` があった位置は、次の行の最上段に当たる
    fixture.row_click(0, 54.0, 54.0);
    assert!(!fixture.track_at(0).mute);
    assert_eq!(fixture.collapsed_rows(), [0, 1]);
}

#[test]
fn t9_the_part_of_a_row_outside_the_list_cannot_be_pressed() {
    let mut fixture = Fixture::row_scene("f209-clipped", &["歌ってみたボーカル"; 8]);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(1.0, NONE);
    // 最上段は時間ルーラーの横の空きにある
    let header = fixture.row_pos(0, 100.0, 15.0);
    assert!(header.y < must(fixture.app().layout().lanes, "lanes").top());
    fixture.click_and_leave(header);
    assert_eq!(fixture.collapsed_rows(), Vec::<usize>::new());

    fixture.hover(pos);
    fixture.lines(1.0, NONE);
    let mute = fixture.row_pos(0, 54.0, 54.0);
    assert!(mute.y < must(fixture.app().layout().lanes, "lanes").top());
    fixture.click_and_leave(mute);
    assert!(!fixture.row_track(0).mute);
    assert_eq!(fixture.app().selected_track(), None);
}

// ---- T10: 同じ描画でそろう ----

impl Fixture {
    /// `pos` を押して、離す描画を 1 回だけ進める。
    fn click_in_one_frame(&mut self, pos: Pos2) {
        self.frame_with(vec![pointer_moved(pos), primary_button(pos, true)]);
        self.frame_with(vec![primary_button(pos, false)]);
    }
}

#[test]
fn t10_toggling_changes_rows_and_lanes_in_the_same_draw() {
    let mut fixture = Fixture::row_scene(
        "f209-same-draw",
        &[
            "歌ってみたボーカル",
            "歌ってみたボーカル",
            "歌ってみたボーカル",
        ],
    );
    fixture.click_row(1);
    let top = fixture.row_top(1);
    let header = fixture.row_pos(1, 100.0, 11.0);

    fixture.click_in_one_frame(header);
    assert_eq!(fixture.lane_offsets(), [0.0, 96.0, 140.0]);
    assert_eq!(fixture.strip_heights(), [96.0, 44.0, 96.0]);
    assert_eq!(fixture.row_top(1), top, "切り替えた行の上端は動かない");
    assert_eq!(fixture.row_texts(1, "MUTE").len(), 0);
    assert_eq!(fixture.collapsed_rows(), [1]);

    fixture.click_in_one_frame(header);
    assert_eq!(fixture.lane_offsets(), [0.0, 96.0, 192.0]);
    assert_eq!(fixture.strip_heights(), [96.0, 96.0, 96.0]);
    assert_eq!(fixture.row_texts(1, "MUTE").len(), 1);
}

#[test]
fn t10_toggling_at_the_bottom_of_the_scroll_pulls_the_rows_down_in_the_same_draw() {
    let mut fixture = Fixture::row_scene("f209-clamp", &["歌ってみたボーカル"; 8]);
    let pos = fixture.lanes_pos(250.0, 10.0);
    fixture.hover(pos);
    fixture.lines(30.0, NONE);
    assert_eq!(fixture.app().vertical_scroll(), 368.0);
    fixture.harness.remove_cursor();
    fixture.harness.run();

    let header = fixture.row_pos(7, 100.0, 11.0);
    fixture.click_in_one_frame(header);
    // 96 × 7 + 44 = 716、表示の高さ 400 → 上限 316
    assert_eq!(fixture.app().vertical_scroll(), 316.0);
    assert_eq!(fixture.lane_offsets()[7], 356.0);
    // 帯は見えている行の分だけ描くので、最後の帯が 8 行目
    assert_eq!(fixture.strip_heights().last(), Some(&44.0));
    let bottom = must(fixture.app().layout().lanes, "lanes").bottom();
    assert_eq!(fixture.app().layout().lane_tops[7] + 44.0, bottom);
}

// ---- T12: 選択を変えない操作と、選択する所 ----

#[test]
fn t12_the_header_and_the_buttons_do_not_change_the_selection() {
    let mut fixture = Fixture::row_scene(
        "f209-keep-selection",
        &[
            "歌ってみたボーカル",
            "歌ってみたボーカル",
            "歌ってみたボーカル",
        ],
    );
    let target = |fixture: &Fixture| {
        vocal_editor_target(fixture.app().selected_track(), fixture.session().document())
    };
    for selected in [None, Some(2)] {
        if let Some(index) = selected {
            fixture.click_row(index);
        }
        let before = (fixture.app().selected_track(), target(&fixture));
        for (x, y) in [(100.0, 11.0), (100.0, 11.0), (54.0, 54.0), (147.0, 54.0)] {
            fixture.row_click(0, x, y);
            assert_eq!(
                (fixture.app().selected_track(), target(&fixture)),
                before,
                "({x}, {y})"
            );
        }
    }
}

#[test]
fn t12_the_name_and_the_gaps_between_the_parts_select_the_row() {
    let mut fixture =
        Fixture::row_scene("f209-select", &["歌ってみたボーカル", "歌ってみたボーカル"]);
    // 名前、`MUTE` と `SOLO` の間、名前と `MUTE` の間、`MUTE` の下
    for (x, y) in [(50.0, 29.0), (101.0, 54.0), (54.0, 42.0), (54.0, 65.5)] {
        fixture.click_row(1);
        fixture.row_click(0, x, y);
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.row_track(0).id),
            "({x}, {y})"
        );
        assert!(!fixture.row_track(0).mute && !fixture.row_track(0).solo);
    }
}

#[test]
fn t12_the_missing_mark_and_an_elided_name_select_the_row_while_hovered() {
    let mut fixture = Fixture::new("f209-select-hovered");
    let long = fixture.tmp.write(&format!("{LONG_NAME}.wav"), &l1_wav());
    let other = fixture.tmp.write("q.wav", &l1_wav());
    let project = super::project::make_project(fixture.tmp.path(), "two", &[&long, &other], &[]);
    std::fs::remove_file(&long).unwrap();
    fixture.open_dir(&project);
    fixture.set_list_width(120.0);

    for text in ["参照切れ", LONG_NAME] {
        fixture.click_row(1);
        let pos = text_rect(&fixture.row_text(0, text)).center();
        fixture.harness.hover_at(pos);
        for _ in 0..30 {
            fixture.harness.step();
        }
        fixture.click_at(pos);
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.row_track(0).id),
            "{text}"
        );
    }
}

// ---- T13: 切り替えは文書を変えない ----

#[test]
fn t13_the_header_changes_neither_the_history_nor_the_unsaved_mark() {
    let mut fixture = Fixture::row_scene(
        "f209-no-history",
        &["歌ってみたボーカル", "歌ってみたボーカル"],
    );
    fixture.save_as("kept");
    let state = |fixture: &Fixture| {
        (
            fixture.history(),
            fixture.project_line(),
            fixture.session().can_undo(),
            fixture.session().is_dirty(),
        )
    };
    let before = state(&fixture);
    fixture.toggle_collapsed_row(1);
    assert_eq!(fixture.collapsed_rows(), [1]);
    assert_eq!(state(&fixture), before);

    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().layout().track_list, None);
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.lane_offsets(), [0.0, 96.0]);
    assert_eq!(fixture.collapsed_rows(), [1]);
}

// ---- T14: 読み上げと、操作を受けないとき ----

#[test]
fn t14_the_parts_are_named_after_the_track() {
    let mut fixture = Fixture::row_scene("f209-names", &["歌ってみたボーカル"]);
    for name in ["「t0」を縮小", "「t0」をミュート", "「t0」をソロ"] {
        assert!(fixture.has_list_button(name), "{name}");
    }
    fixture.toggle_collapsed_row(0);
    assert!(fixture.has_list_button("「t0」を展開"));
    assert!(!fixture.has_list_button("「t0」を縮小"));
}

#[test]
fn t14_nothing_changes_while_a_confirm_dialog_is_shown() {
    let mut fixture = Fixture::row_scene("f209-dialog", &["歌ってみたボーカル"]);
    let header = fixture.row_pos(0, 100.0, 11.0);
    let mute = fixture.row_pos(0, 54.0, 54.0);
    let solo = fixture.row_pos(0, 147.0, 54.0);
    let volume = fixture.row_pos(0, 101.0, 79.0);
    fixture.file_item("新規プロジェクト");
    assert!(
        fixture
            .painted_texts()
            .iter()
            .any(|text| text == "変更を保存しますか?"),
        "確認のダイアログが出ている"
    );
    let history = fixture.history();
    for pos in [header, mute, solo, volume] {
        fixture.click_at(pos);
    }
    assert_eq!(fixture.collapsed_rows(), Vec::<usize>::new());
    assert!(!fixture.track_at(0).mute && !fixture.track_at(0).solo);
    assert_eq!(fixture.track_at(0).volume_db, 0.0);
    assert_eq!(fixture.history(), history);
}

#[test]
fn t14_nothing_changes_while_the_shutdown_waits() {
    let (mut fixture, stop) =
        super::autosave::g7_shutdown_wait_with_redo_and_unsaved_change("f209-shutdown");
    let history = fixture.history();
    let header = fixture.row_pos(0, 100.0, 11.0);
    let mute = fixture.row_pos(0, 54.0, 54.0);
    let solo = fixture.row_pos(0, 147.0, 54.0);
    let volume = fixture.row_pos(0, 101.0, 79.0);
    let db = fixture.track_at(0).volume_db;
    for name in ["「a」をミュート", "「a」をソロ"] {
        assert!(
            fixture.list_button(name).accesskit_node().is_disabled(),
            "{name}"
        );
    }
    for pos in [header, mute, solo, volume] {
        fixture.click_in_one_frame(pos);
        fixture.harness.run_steps(2);
    }
    assert_eq!(fixture.collapsed_rows(), Vec::<usize>::new());
    assert!(!fixture.track_at(0).mute && !fixture.track_at(0).solo);
    assert_eq!(fixture.track_at(0).volume_db, db);
    assert_eq!(fixture.history(), history);
    stop.release();
}

// ---- 音量スライダーの補助 ----

/// スライダーの部品の中心の、行の上端からの位置 (部品は 67〜91 px)。
const SLIDER_Y: f32 = 79.0;
/// 一覧の幅が 200 px のときの、0 dB の位置の x (つまみの中心は 20〜182 px で、0 dB は左端から 60/66)。
const ZERO_X: f32 = 167.272_73;

impl Fixture {
    fn row_volume(&self, index: usize) -> f64 {
        self.row_track(index).volume_db
    }

    fn set_volume_of(&mut self, index: usize, db: f64) {
        let track = self.row_track(index).id;
        self.session_mut().apply(Command::SetVolume { track, db });
        self.harness.run();
    }

    fn slider_pos(&self, index: usize, x: f32) -> Pos2 {
        self.row_pos(index, x, SLIDER_Y)
    }

    /// 読み上げの名前が `name` のスライダーの値。
    fn slider_number(&self, name: &str) -> Option<f64> {
        self.harness
            .query_by_role_and_label(Role::Slider, name)
            .and_then(|node| node.accesskit_node().numeric_value())
    }

    /// 出ている吹き出しの (枠, 文)。 吹き出しの文は ` dB` で終わり、「詳細」の欄は数値と `dB` を分けて描く。
    fn balloons(&self) -> Vec<(Rect, String)> {
        self.shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Text(text) if text.galley.text().ends_with(" dB") => {
                    assert_eq!(text_style(&text), (12.0, TEXT), "吹き出しの文字");
                    // 枠は、文の周りに左右 12 px・上下 6 px の余白と 1 px の線
                    let rect = text_rect(&text).expand2(egui::vec2(13.0, 7.0));
                    Some((rect, text.galley.text().to_string()))
                }
                _ => None,
            })
            .collect()
    }

    fn balloon_texts(&self) -> Vec<String> {
        self.balloons().into_iter().map(|(_, text)| text).collect()
    }

    #[track_caller]
    fn balloon(&self) -> (Rect, String) {
        let found = self.balloons();
        assert_eq!(found.len(), 1, "吹き出しが 1 つある: {found:?}");
        found[0].clone()
    }

    fn set_scroll(&mut self, scroll: f32) {
        self.harness
            .state_mut()
            .set_vertical_scroll_for_test(f64::from(scroll));
        self.harness.run();
        assert_eq!(
            self.app().vertical_scroll(),
            f64::from(scroll),
            "スクロール"
        );
    }

    /// `index` 行目の部品の上端が `y` になるスクロール量 (行はすべて展開)。
    fn scroll_to_put(&self, index: usize, offset_in_row: f32, y: f32) -> f32 {
        let ruler_bottom = must(self.app().layout().lanes, "lanes").top();
        ruler_bottom + 96.0 * index as f32 + offset_in_row - y
    }

    /// 押して、離す (それぞれ 1 回の描画)。
    fn click_slider(&mut self, pos: Pos2) {
        self.press_with(pos, NONE);
        self.release_with(pos, NONE);
        self.harness.run();
    }
}

#[track_caller]
fn assert_db(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-3,
        "音量 {actual} は {expected} のはず"
    );
}

fn two_vocals(label: &str) -> Fixture {
    Fixture::row_scene(label, &["歌ってみたボーカル", "歌ってみたボーカル"])
}

// ---- T6: 「詳細」と同じ値と操作 ----

#[test]
fn t6_a_click_on_the_list_slider_sets_the_value_at_the_position() {
    let mut fixture = two_vocals("f209-volume-click");
    for (x, db) in [
        (20.0, -60.0),
        (12.0, -60.0),
        (60.5, -43.5),
        (101.0, -27.0),
        (182.0, 6.0),
        (190.0, 6.0),
    ] {
        fixture.set_volume_of(0, -12.0);
        let history = fixture.history();
        let pos = fixture.slider_pos(0, x);
        fixture.click_slider(pos);
        assert_db(fixture.row_volume(0), db);
        assert_eq!(fixture.history(), history + 1, "x = {x}");
        assert_eq!(fixture.row_volume(1), 0.0, "x = {x}: ほかの行");
        fixture.ctrl_z();
        assert_db(fixture.row_volume(0), -12.0);
    }
}

#[test]
fn t6_a_move_under_4px_is_a_click_and_4px_is_a_drag_with_one_undo() {
    let mut fixture = two_vocals("f209-volume-drag");
    let start = fixture.slider_pos(0, 101.0);
    let history = fixture.history();

    // 3 px: 押した位置の値のクリック
    fixture.press_with(start, NONE);
    fixture.move_to(start + egui::vec2(3.0, 0.0));
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.row_volume(0), 0.0, "離すまで変わらない");
    fixture.release_with(start + egui::vec2(3.0, 0.0), NONE);
    assert_db(fixture.row_volume(0), -27.0);
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();

    // 4 px: ドラッグ。 途中は履歴を積まず、離した位置の値の 1 回になる
    fixture.press_with(start, NONE);
    fixture.move_to(start + egui::vec2(4.0, 0.0));
    assert!(fixture.session().in_transaction());
    assert_db(fixture.row_volume(0), -27.0 + 4.0 * 66.0 / 162.0);
    let end = fixture.slider_pos(0, 60.5);
    fixture.move_to(end);
    assert_db(fixture.row_volume(0), -43.5);
    assert_eq!(fixture.history(), history, "ドラッグの間は積まない");
    fixture.release_with(end, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    fixture.ctrl_z();
    assert_eq!(fixture.row_volume(0), 0.0);
    assert_eq!(fixture.history(), history);
}

#[test]
fn t6_the_list_slider_works_whatever_is_selected_or_shown() {
    let mut fixture = two_vocals("f209-volume-anywhere");
    let target = |fixture: &Fixture| {
        vocal_editor_target(fixture.app().selected_track(), fixture.session().document())
    };
    let press = |fixture: &mut Fixture, what: &str| {
        fixture.set_volume_of(0, 0.0);
        let before = (fixture.app().selected_track(), target(fixture));
        let pos = fixture.slider_pos(0, 101.0);
        fixture.click_slider(pos);
        assert_db(fixture.row_volume(0), -27.0);
        assert_eq!(fixture.row_volume(1), 0.0, "{what}: 押していない行");
        assert_eq!(
            (fixture.app().selected_track(), target(fixture)),
            before,
            "{what}: 選択と表示対象"
        );
        // ドラッグも同じ
        let end = fixture.slider_pos(0, 60.5);
        fixture.press_with(pos, NONE);
        fixture.move_to(end);
        fixture.release_with(end, NONE);
        fixture.harness.run();
        assert_db(fixture.row_volume(0), -43.5);
        assert_eq!(fixture.row_volume(1), 0.0, "{what}: 押していない行");
    };

    assert_eq!(fixture.app().selected_track(), None);
    press(&mut fixture, "未選択");
    fixture.click_row(1);
    press(&mut fixture, "別のトラックを選択");
    fixture.show_guide();
    assert!(fixture.app().layout().guide.is_some(), "ガイド");
    press(&mut fixture, "ガイド");
    fixture.toggle_panel("右ペイン");
    assert_eq!(fixture.app().layout().side_pane, None, "右ペインを隠した");
    press(&mut fixture, "右ペインを隠している");
    let id = fixture.row_track(0).id;
    fixture.session_mut().apply(Command::SetVisible {
        track: id,
        visible: false,
    });
    fixture.harness.run();
    press(&mut fixture, "非表示");
}

#[test]
fn t6_the_list_slider_works_on_a_missing_track() {
    let (mut fixture, _, _) = super::project::s14("f209-missing-volume", None);
    // 操作しない行を選んでおき、選択が移ることも外れることも分かるようにする
    fixture.click_row(1);
    let selected = fixture.app().selected_track();
    assert_eq!(selected, Some(fixture.row_track(1).id));
    let pos = fixture.slider_pos(0, 101.0);
    fixture.click_slider(pos);
    assert_db(fixture.row_volume(0), -27.0);
    assert_eq!(fixture.row_volume(1), 0.0);
    assert_eq!(fixture.app().selected_track(), selected);
}

#[test]
fn t6_an_input_in_the_detail_pane_is_committed_before_the_list_slider_changes() {
    let mut fixture = two_vocals("f209-volume-commit");
    fixture.click_row(1);
    fixture.show_detail();
    let history = fixture.history();
    fixture.replace_text("名前", "renamed");
    assert_eq!(fixture.row_track(1).name, "t1", "まだ確定していない");

    let pos = fixture.slider_pos(0, 101.0);
    fixture.click_slider(pos);
    assert_eq!(fixture.row_track(1).name, "renamed");
    assert_db(fixture.row_volume(0), -27.0);
    assert_eq!(fixture.history(), history + 2);
    fixture.ctrl_z();
    assert_eq!(fixture.row_volume(0), 0.0);
    assert_eq!(fixture.row_track(1).name, "renamed");
}

#[test]
fn t6_the_detail_slider_and_the_list_slider_change_only_their_own_track() {
    let mut fixture = two_vocals("f209-volume-both");
    fixture.click_row(1);
    fixture.show_detail();
    let history = fixture.history();

    // 「詳細」のドラッグの最中に、離す出来事なしで一覧を押す。 「詳細」のドラッグはその時点の値で確定する
    let detail = fixture.volume_slider_at(0.5);
    let moved = fixture.volume_slider_at(0.25);
    fixture.press_with(detail, NONE);
    fixture.move_to(moved);
    assert_db(fixture.row_volume(1), -43.5);
    let list = fixture.slider_pos(0, 101.0);
    fixture.frame_with(vec![primary_button(list, true)]);
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    fixture.release_with(list, NONE);
    fixture.harness.run();
    assert_db(fixture.row_volume(0), -27.0);
    assert_db(fixture.row_volume(1), -43.5);

    let detail = fixture.volume_slider_at(0.5);
    fixture.click_slider(detail);
    assert_db(fixture.row_volume(1), -27.0);
    assert_db(fixture.row_volume(0), -27.0);
    assert_eq!(fixture.history(), history + 3);
}

#[test]
fn t6_losing_the_focus_commits_the_drag_and_replacing_the_project_asks_and_leaves_it_alone() {
    let mut fixture = two_vocals("f209-volume-focus");
    let history = fixture.history();
    let start = fixture.slider_pos(0, 101.0);
    let moved = fixture.slider_pos(0, 60.5);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    fixture.frame_with(vec![Event::WindowFocused(false)]);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.history(), history + 1);
    assert_db(fixture.row_volume(0), -43.5);
    assert_eq!(fixture.balloon_texts(), Vec::<String>::new());

    let mut fixture = Fixture::row_scene("f209-volume-replace", &["歌ってみたボーカル"]);
    let start = fixture.slider_pos(0, 101.0);
    let moved = fixture.slider_pos(0, 60.5);
    fixture.press_with(start, NONE);
    fixture.move_to(moved);
    assert!(fixture.session().in_transaction());
    fixture.replace_by_opening_a_project("t0.wav");
    assert!(!fixture.session().in_transaction());
    assert_eq!(fixture.row_volume(0), 0.0, "新しいドキュメントの値");
    let history = fixture.history();
    let later = fixture.slider_pos(0, 182.0);
    fixture.move_to(later);
    fixture.release_with(later, NONE);
    fixture.harness.run();
    assert_eq!(fixture.row_volume(0), 0.0);
    assert_eq!(fixture.history(), history);
}

#[test]
fn t6_replacing_the_project_forgets_the_places_of_the_list_sliders() {
    let mut fixture = two_vocals("f209-volume-forget");
    assert_eq!(fixture.app().layout().track_volume_sliders.len(), 2);
    let ctx = fixture.harness.ctx.clone();
    fixture.harness.state_mut().handle_event_for_test(
        &ctx,
        vox_core::SessionEvent::ProjectOpened {
            path: PathBuf::from("replaced.voxproj"),
            view: vox_core::ViewSettings::default(),
        },
    );
    // 次の描画の入力処理は、描き直す前の位置を使うので、差し替えで空にする
    assert!(fixture.app().layout().track_volume_sliders.is_empty());
}

#[test]
fn t6_only_the_shown_part_of_the_slider_can_be_pressed() {
    let mut fixture = two_vocals("f209-volume-edges");
    // (x, y, 値が変わるか)。 部品は横 12〜190 px、縦 67〜91 px
    for (x, y, changes) in [
        (101.0, 66.5, false),
        (101.0, 67.5, true),
        (101.0, 90.5, true),
        (101.0, 91.5, false),
        (11.5, 79.0, false),
        (12.5, 79.0, true),
        (189.5, 79.0, true),
        (190.5, 79.0, false),
    ] {
        fixture.click_row(1);
        fixture.set_volume_of(0, -12.0);
        let pos = fixture.row_pos(0, x, y);
        fixture.click_slider(pos);
        assert_eq!(fixture.row_volume(0) != -12.0, changes, "({x}, {y})");
        // 部品のすき間のクリックは行を選び、部品のクリックは選択を変えない
        let selected = if changes { 1 } else { 0 };
        assert_eq!(
            fixture.app().selected_track(),
            Some(fixture.row_track(selected).id),
            "({x}, {y}): 選択"
        );
    }
}

#[test]
fn t6_the_part_of_the_slider_outside_the_list_is_not_pressed() {
    let mut fixture = Fixture::row_scene("f209-volume-clipped", &["歌ってみたボーカル"; 8]);
    let top = must(fixture.app().layout().lanes, "lanes").top();
    // 1 行目の部品を、時間ルーラーの横の空きに半分出す
    let scroll = fixture.scroll_to_put(0, 67.0, top - 12.0);
    fixture.set_scroll(scroll);
    let outside = fixture.row_pos(0, 101.0, 67.0 + 6.0);
    assert!(outside.y < top);
    fixture.click_slider(outside);
    assert_eq!(fixture.row_volume(0), 0.0, "表示の外");
    let inside = fixture.row_pos(0, 101.0, 67.0 + 18.0);
    assert!(inside.y > top);
    fixture.click_slider(inside);
    assert_db(fixture.row_volume(0), -27.0);
}

#[test]
fn t6_the_slider_is_not_pressed_on_the_border_of_the_lower_pane() {
    let mut fixture = Fixture::row_scene("f209-volume-border", &["歌ってみたボーカル"; 8]);
    let bottom = fixture.list().bottom();
    // 5 行目の部品が、一覧の下端をまたぐ
    let scroll = fixture.scroll_to_put(4, 67.0, bottom - 10.0);
    fixture.set_scroll(scroll);
    let x = fixture.list().left() + 101.0;
    assert!(
        must(fixture.app().layout().lower_handle, "lower_handle").contains(pos2(x, bottom)),
        "一覧の下端は、下段の境界"
    );
    fixture.click_slider(pos2(x, bottom));
    assert_eq!(fixture.row_volume(4), 0.0, "境界の上");
    fixture.click_slider(pos2(x, bottom - 1.0));
    assert_db(fixture.row_volume(4), -27.0);
}

// ---- T7: 吸い付き ----

#[test]
fn t7_the_list_volume_snaps_to_0_db_within_4px_unless_alt_is_held() {
    let mut fixture = two_vocals("f209-volume-snap");
    for (offset, snapped) in [(-5.0, false), (-4.0, true), (4.0, true), (5.0, false)] {
        fixture.set_volume_of(0, -12.0);
        let pos = fixture.slider_pos(0, ZERO_X + offset);
        fixture.click_slider(pos);
        let value = fixture.row_volume(0);
        assert_eq!(value == 0.0, snapped, "{offset} px: {value}");
        assert!(value.abs() < 2.5, "{offset} px: {value}");
    }
    for offset in [-4.0, 4.0] {
        fixture.set_volume_of(0, -12.0);
        let pos = fixture.slider_pos(0, ZERO_X + offset);
        fixture.hold(ALT);
        fixture.click_with(pos, ALT);
        fixture.hold(NONE);
        let value = fixture.row_volume(0);
        assert!(
            value != 0.0 && value.abs() < 2.0,
            "Alt のクリック {offset} px: {value}"
        );
    }
}

#[test]
fn t7_pressing_and_releasing_alt_during_a_list_drag_changes_the_value() {
    let mut fixture = two_vocals("f209-volume-alt-drag");
    let start = fixture.slider_pos(0, 101.0);
    let near = fixture.slider_pos(0, ZERO_X + 3.0);
    fixture.press_with(start, NONE);
    fixture.move_to(near);
    assert_eq!(fixture.row_volume(0), 0.0);
    // ポインターは動かさない
    fixture.hold(ALT);
    assert_db(fixture.row_volume(0), 3.0 * 66.0 / 162.0);
    fixture.hold(NONE);
    assert_eq!(fixture.row_volume(0), 0.0);
    fixture.release_with(near, NONE);
    fixture.harness.run();
    assert_eq!(fixture.row_volume(0), 0.0);
}

#[test]
fn t7_a_narrow_list_reaches_the_maximum_volume() {
    let mut fixture = two_vocals("f209-volume-narrow");
    fixture.set_list_width(120.0);
    // 幅 120 px のとき、部品は 12〜110 px、つまみの中心は 20〜102 px
    for x in [102.0, 103.0, 110.0] {
        fixture.set_volume_of(0, -12.0);
        let pos = fixture.slider_pos(0, x);
        fixture.click_slider(pos);
        assert_eq!(fixture.row_volume(0), 6.0, "x = {x}");
    }
}

#[test]
fn t7_a_value_typed_in_the_detail_pane_is_shown_in_the_list_as_it_is() {
    let mut fixture = two_vocals("f209-volume-typed");
    fixture.click_row(0);
    fixture.show_detail();
    fixture.replace_text("音量", "0.1");
    fixture.press_enter();
    assert_eq!(fixture.row_volume(0), 0.1);
    assert_eq!(fixture.slider_number("「t0」の音量"), Some(0.1));
}

// ---- T8: 吹き出し ----

#[test]
fn t8_the_balloon_is_shown_from_the_press_to_the_release() {
    let mut fixture = two_vocals("f209-balloon");
    fixture.set_volume_of(0, -6.0);
    assert_eq!(fixture.balloon_texts(), Vec::<String>::new());
    // 溝を押して動かさない間は、変わる前の値
    let start = fixture.slider_pos(0, 20.0);
    fixture.press_with(start, NONE);
    assert_eq!(fixture.balloon_texts(), ["-6.0 dB"]);
    assert_db(fixture.row_volume(0), -6.0);
    let zero = fixture.slider_pos(0, ZERO_X);
    fixture.move_to(zero);
    assert_eq!(fixture.balloon_texts(), ["0.0 dB"]);
    let end = fixture.slider_pos(0, 182.0);
    fixture.move_to(end);
    assert_eq!(fixture.balloon_texts(), ["6.0 dB"]);
    fixture.release_with(end, NONE);
    assert_eq!(fixture.balloon_texts(), Vec::<String>::new());
    assert_eq!(fixture.row_volume(0), 6.0);
}

#[test]
fn t8_the_balloon_is_under_the_knob_and_looks_like_a_tooltip() {
    let mut fixture = two_vocals("f209-balloon-place");
    for db in [-6.0, -27.0] {
        fixture.set_volume_of(1, db);
        // つまみの中心は 20〜182 px
        let knob_x = 20.0 + 162.0 * (db as f32 + 60.0) / 66.0;
        let pos = fixture.slider_pos(1, knob_x);
        fixture.press_with(pos, NONE);
        let (frame, _) = fixture.balloon();
        let list_left = fixture.list().left();
        assert_near(frame.center().x, list_left + knob_x, 0.5, "横の中央");
        // 部品の下端 (91 px) から 2 px
        assert_near(frame.top(), fixture.row_top(1) + 93.0, 0.5, "上端");
        let frames: Vec<(Color32, Stroke, CornerRadius)> = fixture
            .shapes()
            .into_iter()
            .filter_map(|shape| match shape {
                Shape::Rect(shape) if (shape.rect.center() - frame.center()).length() < 1.0 => {
                    (shape.blur_width == 0.0).then_some((
                        shape.fill,
                        shape.stroke,
                        shape.corner_radius,
                    ))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            frames,
            [(
                Color32::from_rgb(0x1C, 0x1F, 0x26),
                Stroke::new(1.0, Color32::from_rgb(0x2A, 0x2F, 0x3A)),
                CornerRadius::same(14),
            )],
            "枠"
        );
        // メニューと同じ下への影 (ずらし 8、ぼかし 16)
        let shadow = fixture.shapes().into_iter().any(|shape| {
            matches!(shape, Shape::Rect(shape)
                if shape.blur_width == 16.0
                    && shape.fill == Color32::from_black_alpha(90)
                    && (shape.rect.center() - frame.center() - egui::vec2(0.0, 8.0)).length() < 1.0)
        });
        assert!(shadow, "影");
        fixture.release_with(pos, NONE);
    }
}

#[test]
fn t8_the_balloon_stays_within_the_left_edge_of_the_window() {
    let mut fixture = two_vocals("f209-balloon-left");
    fixture.set_volume_of(0, -60.0);
    let pos = fixture.slider_pos(0, 20.0);
    fixture.press_with(pos, NONE);
    let (frame, text) = fixture.balloon();
    assert_eq!(text, "-60.0 dB");
    assert!(frame.width() > 40.0, "つまみの中央に置くと左に出る幅");
    assert_near(frame.left(), 0.0, 0.5, "左端");
    fixture.release_with(pos, NONE);
}

#[test]
fn t8_the_balloon_is_not_shown_once_the_knob_leaves_the_top_of_the_list() {
    let mut fixture = Fixture::row_scene("f209-balloon-top", &["歌ってみたボーカル"; 8]);
    let top = must(fixture.app().layout().lanes, "lanes").top();
    // つまみは行の上端から 71〜87 px
    for (scroll, shown) in [(86.0, true), (87.0, false)] {
        fixture.set_scroll(scroll);
        let pos = pos2(fixture.list().left() + 101.0, top + 2.0);
        fixture.press_with(pos, NONE);
        assert_eq!(!fixture.balloons().is_empty(), shown, "スクロール {scroll}");
        fixture.release_with(pos, NONE);
    }
    // 押している間のスクロールで、出たり消えたりする
    fixture.set_scroll(0.0);
    let pos = fixture.slider_pos(0, 101.0);
    fixture.press_with(pos, NONE);
    fixture.balloon();
    for (scroll, shown) in [(87.0, false), (86.0, true)] {
        fixture.set_scroll(scroll);
        assert_eq!(!fixture.balloons().is_empty(), shown, "押したまま {scroll}");
    }
    // 行が全部外に出ても出さない
    fixture.set_scroll(200.0);
    assert_eq!(fixture.balloon_texts(), Vec::<String>::new());
    fixture.release_with(pos, NONE);
}

#[test]
fn t8_the_balloon_is_shown_while_any_of_the_knob_is_above_the_bottom_of_the_list() {
    let mut fixture = Fixture::row_scene("f209-balloon-bottom", &["歌ってみたボーカル"; 8]);
    let bottom = fixture.list().bottom();
    for (knob_top, shown) in [(bottom - 1.0, true), (bottom, false)] {
        let scroll = fixture.scroll_to_put(4, 71.0, knob_top);
        fixture.set_scroll(scroll);
        // 部品の上の 4 px は一覧に残る
        let pos = pos2(fixture.list().left() + 101.0, knob_top - 2.0);
        fixture.press_with(pos, NONE);
        assert_eq!(
            !fixture.balloons().is_empty(),
            shown,
            "つまみの上端 {knob_top}"
        );
        if shown {
            // 一覧の下にはみ出しても、ウィンドウに入るので下に出す
            let (frame, _) = fixture.balloon();
            assert_near(frame.top(), fixture.row_top(4) + 93.0, 0.5, "上端");
        }
        fixture.release_with(pos, NONE);
    }
}

#[test]
fn t8_there_is_no_balloon_for_the_detail_slider() {
    let mut fixture = two_vocals("f209-balloon-detail");
    fixture.click_row(0);
    fixture.show_detail();
    let pos = fixture.volume_slider_at(0.5);
    fixture.press_with(pos, NONE);
    assert_eq!(fixture.balloon_texts(), Vec::<String>::new());
    fixture.release_with(pos, NONE);
}

#[test]
fn t8_the_balloon_goes_away_when_the_list_is_hidden_or_the_track_is_gone() {
    let mut fixture = two_vocals("f209-balloon-hidden");
    let pos = fixture.slider_pos(0, 101.0);
    fixture.press_with(pos, NONE);
    fixture.balloon();
    fixture.toggle_panel("トラック一覧");
    assert_eq!(fixture.app().layout().track_list, None);
    assert!(fixture.app().layout().track_volume_sliders.is_empty());
    assert_eq!(fixture.balloon_texts(), Vec::<String>::new());
    fixture.release_with(pos, NONE);

    let mut fixture = Fixture::row_scene("f209-balloon-gone", &["歌ってみたボーカル"]);
    let pos = fixture.slider_pos(0, 101.0);
    fixture.press_with(pos, NONE);
    fixture.balloon();
    fixture.ctrl_z();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(fixture.balloon_texts(), Vec::<String>::new());
    let moved = pos + egui::vec2(8.0, 0.0);
    fixture.move_to(moved);
    fixture.release_with(moved, NONE);
    fixture.harness.run();
    assert!(!fixture.session().in_transaction());
}

// ---- f212 K12・K13: ← / → で出る吹き出し ----

impl Fixture {
    /// 描画の時刻を `time` 秒にして、1 回描く (以後の描画も、変えるまで同じ時刻)。
    fn frame_at(&mut self, time: f64) {
        self.harness.input_mut().time = Some(time);
        self.harness.step();
    }

    /// `index` 行目の音量スライダーをクリックして枠を付け、値を `db` にする。
    fn frame_list_volume(&mut self, index: usize, db: f64) {
        let pos = self.slider_pos(index, 101.0);
        self.click_slider(pos);
        self.set_volume_of(index, db);
    }

    /// 1 回の描画に、`key` の押下だけを入れる。
    fn key_frame(&mut self, key: Key) {
        self.frame_with(vec![key_event(Modifiers::NONE, key)]);
    }

    /// 次の描画の要求が `limit` ミリ秒以下で出ている。
    #[track_caller]
    fn assert_repaint_within(&self, limit: u64) {
        let requested = self.app().requested_repaint_after();
        assert!(
            requested.is_some_and(|after| after <= Duration::from_millis(limit)),
            "{limit} ms 以内に次の描画を要求する: {requested:?}"
        );
    }
}

fn no_balloon() -> Vec<String> {
    Vec::new()
}

#[test]
fn k12_an_arrow_shows_the_balloon_for_one_second_and_each_press_restarts_it() {
    let mut fixture = two_vocals("f212-k12-second");
    fixture.frame_list_volume(0, -3.0);
    fixture.frame_at(1000.0);
    assert_eq!(fixture.balloon_texts(), no_balloon(), "押す前");

    fixture.key_frame(Key::ArrowRight);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "押した描画");
    fixture.harness.run_steps(3);
    fixture.frame_at(1000.875);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"]);
    // 入力がなくても消えるように、残り時間 (125 ms) 以内に次の描画を要求する
    fixture.assert_repaint_within(125);
    fixture.frame_at(1000.99);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "0.99 秒後");
    fixture.assert_repaint_within(11);
    fixture.frame_at(1001.0);
    assert_eq!(fixture.balloon_texts(), no_balloon(), "1.0 秒後");
    let requested = fixture.app().requested_repaint_after();
    assert!(
        requested.is_some_and(|after| after > Duration::from_millis(100)),
        "消えた後は、描き続けない: {requested:?}"
    );

    fixture.frame_at(2000.0);
    fixture.key_frame(Key::ArrowRight);
    fixture.frame_at(2000.9);
    fixture.key_frame(Key::ArrowRight);
    assert_eq!(fixture.balloon_texts(), ["-1.5 dB"]);
    for (time, shown) in [(2001.0, true), (2001.89, true), (2001.91, false)] {
        fixture.frame_at(time);
        assert_eq!(!fixture.balloons().is_empty(), shown, "時刻 {time}");
    }
}

#[test]
fn k12_a_press_at_the_end_shows_the_balloon_without_changing_the_value() {
    let mut fixture = two_vocals("f212-k12-end");
    fixture.frame_list_volume(0, 6.0);
    let history = fixture.history();
    fixture.frame_at(1000.0);
    fixture.key_frame(Key::ArrowRight);
    assert_eq!(fixture.balloon_texts(), ["6.0 dB"]);
    assert_eq!(fixture.history(), history);
}

#[test]
fn k12_there_is_no_balloon_for_the_arrows_on_the_detail_slider() {
    let mut fixture = two_vocals("f212-k12-detail");
    fixture.click_row(0);
    fixture.show_detail();
    let pos = fixture.volume_slider_at(0.5);
    fixture.click_slider(pos);
    let db = fixture.row_volume(0);
    fixture.frame_at(1000.0);
    fixture.key_frame(Key::ArrowRight);
    assert!(fixture.row_volume(0) > db, "前提: 値は変わる");
    assert_eq!(fixture.balloon_texts(), no_balloon());
    // 一覧のスライダーで出した後に「詳細」で押すと、前の分も消える
    fixture.frame_list_volume(0, -3.0);
    fixture.frame_at(2000.0);
    fixture.key_frame(Key::ArrowRight);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "前提");
    let pos = fixture.volume_slider_at(0.5);
    fixture.press_with(pos, NONE);
    fixture.release_with(pos, NONE);
    fixture.key_frame(Key::ArrowRight);
    assert_eq!(fixture.balloon_texts(), no_balloon());
}

#[test]
fn k13_the_balloon_goes_away_with_the_frame_and_does_not_come_back() {
    for removal in [
        "外の押し",
        "同じ描画で外を押して押し直す",
        "Esc",
        "同じ描画で Esc の後に押し直す",
        "Tab",
        "押さずに別の行のスライダーへ移る",
    ] {
        let mut fixture = two_vocals("f212-k13-frame");
        fixture.frame_list_volume(0, -3.0);
        let slider = fixture.slider_pos(0, 101.0);
        let blank = fixture.blank_pos();
        fixture.frame_at(1000.0);
        fixture.key_frame(Key::ArrowRight);
        assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "{removal}: 前提");
        match removal {
            "外の押し" => {
                fixture.press_with(blank, NONE);
                assert_eq!(fixture.balloon_texts(), no_balloon(), "{removal}");
                fixture.release_with(blank, NONE);
            }
            "同じ描画で外を押して押し直す" => {
                fixture.frame_with(vec![
                    Event::PointerMoved(blank),
                    primary_button(blank, true),
                    primary_button(blank, false),
                    Event::PointerMoved(slider),
                    primary_button(slider, true),
                    primary_button(slider, false),
                ]);
            }
            "Esc" => fixture.key_frame(Key::Escape),
            "同じ描画で Esc の後に押し直す" => {
                fixture.frame_with(vec![
                    key_event(Modifiers::NONE, Key::Escape),
                    Event::PointerMoved(slider),
                    primary_button(slider, true),
                    primary_button(slider, false),
                ]);
            }
            "Tab" => fixture.key_frame(Key::Tab),
            // 読み上げの機能でのフォーカスの移動のように、押さずに枠だけが移る
            _ => {
                let id = fixture.app().layout().track_volume_sliders[1].slider.id;
                fixture
                    .harness
                    .ctx
                    .memory_mut(|memory| memory.request_focus(id));
            }
        }
        fixture.harness.run_steps(3);
        assert_eq!(fixture.balloon_texts(), no_balloon(), "{removal}");
        // 同じスライダーに枠を付け直しても、前の分は出さない
        fixture.press_with(slider, NONE);
        fixture.release_with(slider, NONE);
        fixture.harness.run_steps(3);
        assert_eq!(fixture.balloon_texts(), no_balloon(), "{removal}: 付け直し");
    }
}

#[test]
fn k13_the_balloon_goes_away_when_the_row_is_collapsed_hidden_or_gone() {
    for change in ["行の縮小", "一覧を隠す", "トラックの削除"] {
        let mut fixture = two_vocals("f212-k13-row");
        fixture.frame_list_volume(0, -3.0);
        let track = fixture.row_track(0).id;
        fixture.frame_at(1000.0);
        fixture.key_frame(Key::ArrowRight);
        assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "{change}: 前提");
        match change {
            "行の縮小" => fixture.toggle_collapsed_row(0),
            "一覧を隠す" => fixture.toggle_panel("トラック一覧"),
            // キーでの操作と同じく、押さずに行がなくなる
            _ => {
                assert!(fixture.session_mut().apply(Command::RemoveTrack { track }));
                fixture.harness.step();
            }
        }
        assert_eq!(fixture.balloon_texts(), no_balloon(), "{change}");
        match change {
            "行の縮小" => fixture.toggle_collapsed_row(0),
            "一覧を隠す" => fixture.toggle_panel("トラック一覧"),
            _ => fixture.ctrl_z(),
        }
        assert_eq!(fixture.track_count(), 2, "{change}: 前提");
        fixture.harness.run_steps(3);
        assert_eq!(fixture.balloon_texts(), no_balloon(), "{change}: 戻した後");
    }
}

#[test]
fn k13_pressing_a_slider_with_the_mouse_shows_only_the_pressed_balloon() {
    let mut fixture = two_vocals("f212-k13-mouse");
    fixture.set_volume_of(1, -12.0);
    fixture.frame_list_volume(0, -3.0);
    fixture.frame_at(1000.0);
    fixture.key_frame(Key::ArrowRight);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "前提");
    // 同じ行を押している間は、吹き出しは 1 つ
    let same = fixture.slider_pos(0, 101.0);
    fixture.press_with(same, NONE);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"]);
    fixture.release_with(same, NONE);
    // 別の行を押すと、前の行の分はすぐ消える
    let other = fixture.slider_pos(1, 101.0);
    fixture.press_with(other, NONE);
    assert_eq!(fixture.balloon_texts(), ["-12.0 dB"]);
    fixture.release_with(other, NONE);
    fixture.harness.run_steps(3);
    assert_eq!(fixture.balloon_texts(), no_balloon());
}

// f219 L3: 同じ描画で別の音量を押して、元の行へ押し戻す。 描画の終わりの見直しでは、枠が元の行に戻っているので、
// 押した時点で捨てないと吹き出しが残る
#[test]
fn f219_l3_a_press_on_another_volume_drops_the_key_balloon_at_once() {
    for other in ["別の行", "「詳細」の同じトラック"] {
        let mut fixture = two_vocals("f219-l3-bounce");
        fixture.click_row(0);
        fixture.show_detail();
        fixture.frame_list_volume(0, -3.0);
        let slider = fixture.slider_pos(0, 101.0);
        let pos = if other == "別の行" {
            fixture.slider_pos(1, 101.0)
        } else {
            fixture.volume_slider_at(0.5)
        };
        fixture.frame_at(1000.0);
        fixture.key_frame(Key::ArrowRight);
        assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "{other}: 前提");
        fixture.frame_with(vec![
            Event::PointerMoved(pos),
            primary_button(pos, true),
            primary_button(pos, false),
            Event::PointerMoved(slider),
            primary_button(slider, true),
            primary_button(slider, false),
        ]);
        fixture.harness.run_steps(3);
        assert_eq!(fixture.balloon_texts(), no_balloon(), "{other}");
    }
}

#[test]
fn k13_the_key_balloon_is_shown_while_any_of_the_knob_is_in_the_list() {
    let mut fixture = Fixture::row_scene("f212-k13-scroll", &["歌ってみたボーカル"; 8]);
    let bottom = fixture.list().bottom();
    // つまみは行の上端から 71〜87 px。 部品の上の 4 px は一覧に残るので、枠は付く
    for (knob_top, shown, time) in [(bottom - 1.0, true, 1000.0), (bottom, false, 2000.0)] {
        let scroll = fixture.scroll_to_put(4, 71.0, knob_top);
        fixture.set_scroll(scroll);
        let pos = pos2(fixture.list().left() + 101.0, knob_top - 2.0);
        fixture.click_slider(pos);
        fixture.set_volume_of(4, -3.0);
        fixture.frame_at(time);
        fixture.key_frame(Key::ArrowRight);
        assert_db(fixture.row_volume(4), -2.5);
        assert_eq!(
            !fixture.balloons().is_empty(),
            shown,
            "つまみの上端 {knob_top}"
        );
    }
}

// ---- f217: 吹き出しの残り時間と、描画しない間の処理の間隔 ----

impl Fixture {
    /// 最小化中と同じく、描画せずに `logic_pass` だけを 1 回呼ぶ (eframe が最小化中に使う `Context::run_logic` の中で
    /// 呼ぶ)。 返すのは (アプリが求めた間隔, egui が外へ伝えた間隔のうち最短のもの)。
    fn hidden_pass(&mut self) -> (Option<Duration>, Option<Duration>) {
        let ctx = self.harness.ctx.clone();
        let told = Arc::new(Mutex::new(None::<Duration>));
        let sink = Arc::clone(&told);
        ctx.set_request_repaint_callback(move |info| {
            let mut told = sink.lock().unwrap();
            *told = Some(told.map_or(info.delay, |delay| delay.min(info.delay)));
        });
        let app = self.harness.state_mut();
        let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| app.logic_pass(ctx, None));
        let told = *told.lock().unwrap();
        (self.app().requested_repaint_after(), told)
    }
}

/// アプリが求めた間隔も、egui が外へ伝えた間隔も `millis` ミリ秒。
fn both_millis(millis: u64) -> (Option<Duration>, Option<Duration>) {
    let interval = Some(Duration::from_millis(millis));
    (interval, interval)
}

#[test]
fn f217_m1_hidden_passes_use_the_idle_interval() {
    // 押下から 0.9 秒 (残り 0.1 秒。 何もしていないときの 250 ms より短い) と、0.5 秒 (残り 0.5 秒)
    for (label, time, drawn_within) in [
        ("f217-m1-short", 1000.9, 100),
        ("f217-m1-long", 1000.5, 250),
    ] {
        let mut fixture = two_vocals(label);
        fixture.frame_list_volume(0, -3.0);
        fixture.frame_at(1000.0);
        fixture.key_frame(Key::ArrowRight);
        fixture.frame_at(time);
        assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "前提: 時刻 {time}");
        fixture.assert_repaint_within(drawn_within);
        for pass in 1..=3 {
            assert_eq!(
                fixture.hidden_pass(),
                both_millis(250),
                "時刻 {time} の {pass} 回目"
            );
        }
    }
}

#[test]
fn f217_m2_hidden_passes_keep_the_playing_and_job_intervals() {
    // 再生中は、吹き出しの有無によらず 0
    let mut fixture = two_vocals("f217-m2-playing");
    fixture.frame_list_volume(0, -3.0);
    fixture.session_mut().play();
    fixture.frame_at(1000.0);
    assert!(fixture.session().is_playing(), "前提: 再生中");
    assert_eq!(fixture.balloon_texts(), no_balloon(), "前提");
    assert_eq!(fixture.hidden_pass(), both_millis(0), "再生中");
    fixture.key_frame(Key::ArrowRight);
    fixture.frame_at(1000.9);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "前提");
    // 描画の間隔も、残り時間で延びない
    assert_eq!(
        fixture.app().requested_repaint_after(),
        Some(Duration::ZERO)
    );
    assert_eq!(fixture.hidden_pass(), both_millis(0), "再生中と吹き出し");

    // ジョブ中は、吹き出しの有無によらず 100 ms
    let mut fixture = Fixture::stopping("f217-m2-job");
    let path = fixture.tmp.write("v.wav", &silent_wav(1, &[]));
    fixture.start_load("歌ってみたボーカル", &path);
    fixture.stop(0).wait_arrived();
    fixture.stop(0).release();
    fixture.wait_jobs();
    fixture.settle();
    fixture.frame_list_volume(0, -3.0);
    // メニューを操作すると枠が外れるので、2 本目はセッションに直接頼む
    fixture
        .session_mut()
        .start_load(TrackRole::CoverVocal, path);
    fixture.stop(1).wait_arrived();
    fixture.frame_at(1000.0);
    assert_eq!(fixture.balloon_texts(), no_balloon(), "前提");
    // 直前の描画が残した、すぐに描き直す要求は、描画しない間の 1 回目で egui が外へ 0 として伝える。 先に受けておく
    fixture.hidden_pass();
    assert_eq!(fixture.hidden_pass(), both_millis(100), "ジョブ中");
    fixture.key_frame(Key::ArrowRight);
    // 残り 50 ms
    fixture.frame_at(1000.95);
    assert_eq!(fixture.balloon_texts(), ["-2.5 dB"], "前提");
    fixture.assert_repaint_within(50);
    fixture.hidden_pass();
    assert_eq!(
        fixture.hidden_pass(),
        both_millis(100),
        "ジョブ中と吹き出し"
    );
    // 描画しないままジョブが終わると、250 ms に戻る
    fixture.stop(1).release();
    let deadline = Instant::now() + WAIT_LIMIT;
    while fixture.session().has_running_jobs() {
        fixture.hidden_pass();
        assert!(Instant::now() < deadline, "ジョブが終わらない");
        std::thread::yield_now();
    }
    assert_eq!(fixture.track_count(), 2, "前提: 読み込めた");
    assert_eq!(fixture.hidden_pass(), both_millis(250), "ジョブの後");
}

#[test]
fn f217_m4_the_text_is_gone_in_the_first_frame_after_a_hidden_second() {
    let mut fixture = two_vocals("f217-m4");
    fixture.frame_list_volume(0, -3.0);
    // 押下から 1.0 秒と 1.5 秒で描画を再開する (描画しない間は egui の時刻が進まないので、再開の描画の時刻で与える)
    for (pressed, resumed, text) in [(1000.0, 1001.0, "-2.5 dB"), (2000.0, 2001.5, "-2.0 dB")] {
        fixture.frame_at(pressed);
        fixture.key_frame(Key::ArrowRight);
        assert_eq!(fixture.balloon_texts(), [text], "前提");
        for _ in 0..3 {
            fixture.hidden_pass();
        }
        fixture.frame_at(resumed);
        assert_eq!(
            fixture.balloon_texts(),
            no_balloon(),
            "時刻 {resumed} の最初の描画"
        );
    }
    // 1 秒の前に再開すると、残りの時間だけ出て消える
    fixture.frame_at(3000.0);
    fixture.key_frame(Key::ArrowRight);
    for _ in 0..3 {
        fixture.hidden_pass();
    }
    fixture.frame_at(3000.9);
    assert_eq!(fixture.balloon_texts(), ["-1.5 dB"], "最初の描画");
    fixture.assert_repaint_within(100);
    fixture.frame_at(3001.0);
    assert_eq!(fixture.balloon_texts(), no_balloon(), "1.0 秒後");
}

// ---- T14: 音量の読み上げ ----

#[test]
fn t14_the_volume_slider_is_named_after_the_track_and_tells_its_value() {
    let mut fixture = two_vocals("f209-volume-name");
    assert_eq!(fixture.slider_number("「t0」の音量"), Some(0.0));
    fixture.set_volume_of(0, -6.0);
    assert_eq!(fixture.slider_number("「t0」の音量"), Some(-6.0));
    assert_eq!(fixture.slider_number("「t1」の音量"), Some(0.0));
    fixture.toggle_collapsed_row(0);
    assert_eq!(fixture.slider_number("「t0」の音量"), None, "縮小した行");
    assert_eq!(fixture.slider_number("「t1」の音量"), Some(0.0));
    assert_eq!(fixture.app().layout().track_volume_sliders.len(), 1);
}
