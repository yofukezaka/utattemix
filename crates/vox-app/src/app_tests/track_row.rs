//! トラック一覧の行 (feature doc f209 の `## 検証項目`) の、最上段、トラック名、`MUTE`、`SOLO`。
//!
//! 期待値は design doc の literal。 一覧の幅は、指定がなければ既定の 200 px。

use egui::accesskit::{Role, Toggled};
use egui::epaint::TextShape;
use egui::{CornerRadius, Rect, Stroke, pos2};
use vox_core::{Command, FakeOutput};

use super::audio::{read_left, speakers};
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

    /// `index` 行目の最上段に出ている種類の表記。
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
    fixture.file_item("新規プロジェクト");
    assert!(
        fixture
            .painted_texts()
            .iter()
            .any(|text| text == "変更を保存しますか?"),
        "確認のダイアログが出ている"
    );
    let history = fixture.history();
    for pos in [header, mute, solo] {
        fixture.click_at(pos);
    }
    assert_eq!(fixture.collapsed_rows(), Vec::<usize>::new());
    assert!(!fixture.track_at(0).mute && !fixture.track_at(0).solo);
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
    for name in ["「a」をミュート", "「a」をソロ"] {
        assert!(
            fixture.list_button(name).accesskit_node().is_disabled(),
            "{name}"
        );
    }
    for pos in [header, mute, solo] {
        fixture.click_in_one_frame(pos);
        fixture.harness.run_steps(2);
    }
    assert_eq!(fixture.collapsed_rows(), Vec::<usize>::new());
    assert!(!fixture.track_at(0).mute && !fixture.track_at(0).solo);
    assert_eq!(fixture.history(), history);
    stop.release();
}
