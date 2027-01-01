//! 「詳細」の「自動補正」の欄の、2 つのボタンの並びと欄の高さの画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-28-f203-reduce-explanations.md` の `### 「詳細」の自動補正の欄`、検証項目 J14 の
//! 「詳細」の分と J21)。 ボタンの押せない理由は `disabled_reasons_notes`、押したときの操作は `auto_correction`・
//! `timing_correction`、発音位置のドラッグの文は `onset_edit` と `messages` が確かめる。
//!
//! 期待値は feature doc の literal。 ボタンが 1 行に入る幅は書体で変わるので、テストの中でボタンの幅を測り、境の
//! 1 px 上と 2 px 下で確かめる。

use egui::accesskit::Role;
use egui::{Rect, Shape};

use super::fonts_layout::{SCALES, screen_fixture};
use super::guide::must_part;
use super::vocal_editor::{note_a, note_b};
use super::*;
use crate::theme::BORDER;

const APPLY: &str = "選択を補正";
const CLEAR: &str = "選択の補正を消す";
const TIMING_STRENGTH_HINT: &str = "音符をどれだけ拍に近づけるかを指定します";
/// 丸めで許す幅 (px)。
const PIXEL_ROUNDING: f32 = 0.5;

impl Fixture {
    /// 「自動補正」の欄。
    #[track_caller]
    fn correction_section(&self) -> Rect {
        must(
            self.app().layout().auto_correction_section,
            "auto_correction_section",
        )
    }

    /// (`選択を補正`、`選択の補正を消す`) のボタンの四角。
    #[track_caller]
    fn correction_buttons(&self) -> (Rect, Rect) {
        let apply = must_part(self.side_part(Role::Button, APPLY)).0;
        let clear = must_part(self.side_part(Role::Button, CLEAR)).0;
        (apply, clear)
    }

    /// 右ペインの境界をドラッグして、右ペインの幅を `width` にする。
    #[track_caller]
    pub(super) fn drag_side_pane_to(&mut self, width: f32) {
        let current = self.app().side_pane_width() as f32;
        let handle = must(self.app().layout().side_pane_handle, "side_pane_handle").center();
        self.drag(handle, handle + vec2(current - width, 0.0));
        assert_close(
            self.app().side_pane_width(),
            f64::from(width),
            "右ペインの幅",
        );
    }

    /// 2 つのボタンが 1 行に入る、右ペインの幅の下限。 ボタンの幅を広い右ペインで測って求める。
    #[track_caller]
    fn one_row_side_width(&mut self) -> f32 {
        self.drag_side_pane_to(400.0);
        let (apply, clear) = self.correction_buttons();
        let section = self.correction_section();
        // 欄は、右ペインより境界の分だけ狭いことがある
        let outside = self.app().side_pane_width() as f32 - section.width();
        // ボタン 2 つと間の 6 px と、欄の左右の余白の 8 px ずつ
        apply.width() + 6.0 + clear.width() + 16.0 + outside
    }

    /// インスペクターの下端 (= 「音符」の欄の上端の区切りの線) の y。
    #[track_caller]
    fn inspector_bottom(&self) -> f32 {
        let side = must(self.app().layout().side_pane, "side_pane");
        let mut lines: Vec<f32> = self
            .shapes()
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
        // 下の 2 本が「音符」と「自動補正」の欄の上端
        assert!(lines.len() >= 2, "区切りの線 {lines:?}");
        lines[lines.len() - 2]
    }

    /// 2 つのボタンが左から 1 行に 6 px の間で並び、欄が 171 px で、どちらも欄の内側にあること。
    #[track_caller]
    fn assert_one_row(&self, what: &str) {
        let section = self.correction_section();
        assert!(
            (section.height() - 171.0).abs() <= PIXEL_ROUNDING,
            "{what}: 欄の高さ {} は 171",
            section.height()
        );
        let (apply, clear) = self.correction_buttons();
        assert!(
            (apply.top() - clear.top()).abs() <= PIXEL_ROUNDING,
            "{what}: 上端がそろう {apply:?} {clear:?}"
        );
        assert!(
            (clear.left() - apply.right() - 6.0).abs() <= PIXEL_ROUNDING,
            "{what}: `{APPLY}` が左で、間は 6 px {apply:?} {clear:?}"
        );
        assert_inside(section, [apply, clear], what);
    }

    /// 2 つのボタンが上から 2 段に 6 px の間で並び、欄が 209 px で、どちらも欄の内側にあること。
    #[track_caller]
    fn assert_two_rows(&self, what: &str) {
        let section = self.correction_section();
        assert!(
            (section.height() - 209.0).abs() <= PIXEL_ROUNDING,
            "{what}: 欄の高さ {} は 209",
            section.height()
        );
        let (apply, clear) = self.correction_buttons();
        assert!(
            (apply.left() - clear.left()).abs() <= PIXEL_ROUNDING,
            "{what}: 左端がそろう {apply:?} {clear:?}"
        );
        assert!(
            (clear.top() - apply.bottom() - 6.0).abs() <= PIXEL_ROUNDING,
            "{what}: `{APPLY}` が上で、間は 6 px {apply:?} {clear:?}"
        );
        assert_inside(section, [apply, clear], what);
    }

    /// 2 つのボタンを順に押すと、それぞれ 1 つ履歴に積まれる。
    #[track_caller]
    fn assert_both_buttons_work(&mut self, what: &str) {
        for label in [APPLY, CLEAR] {
            let history = self.history();
            self.press_detail(label);
            assert_eq!(self.history(), history + 1, "{what}: 「{label}」が効く");
        }
    }
}

/// `buttons` が、`section` の左右と下の余白 8 px の内側にあること。
#[track_caller]
fn assert_inside(section: Rect, buttons: [Rect; 2], what: &str) {
    for button in buttons {
        assert!(
            button.left() >= section.left() + 8.0 - PIXEL_ROUNDING
                && button.right() <= section.right() - 8.0 + PIXEL_ROUNDING
                && button.top() >= section.top()
                && button.bottom() <= section.bottom() - 8.0 + PIXEL_ROUNDING,
            "{what}: {button:?} は欄 {section:?} の内側"
        );
    }
}

/// 解析済みの歌声のトラックを「詳細」で開き、音符を 2 つ選んだ場面。
fn selected_notes(label: &str, pixels_per_point: f32) -> Fixture {
    let mut fixture = screen_fixture(label, pixels_per_point);
    fixture.load_and_select("a.wav", 48000, 480_000);
    fixture.install_analysis(vec![note_a(), note_b()], None);
    fixture.show_detail_with_room();
    fixture.select_notes_of(0, &[1, 2]);
    fixture.harness.run();
    fixture
}

// ---- J21: 1 行と 2 段 ----

#[test]
fn j21_the_buttons_share_a_row_from_the_width_that_holds_them() {
    for pixels_per_point in SCALES {
        let what = format!("表示倍率 {pixels_per_point}");
        let mut fixture = selected_notes("acl-j21", pixels_per_point);
        let threshold = fixture.one_row_side_width();

        fixture.drag_side_pane_to(threshold + 1.0);
        fixture.assert_one_row(&what);
        fixture.assert_both_buttons_work(&what);
        let one_row_inspector = fixture.inspector_bottom();
        assert!(
            (fixture.correction_section().top() - one_row_inspector - 253.0).abs()
                <= PIXEL_ROUNDING,
            "{what}: 「音符」の欄は 253 px"
        );

        fixture.drag_side_pane_to(threshold - 2.0);
        fixture.assert_two_rows(&what);
        fixture.assert_both_buttons_work(&what);
        let two_rows_inspector = fixture.inspector_bottom();

        assert!(
            (one_row_inspector - two_rows_inspector - 38.0).abs() <= PIXEL_ROUNDING,
            "{what}: インスペクターは 38 px 高い ({one_row_inspector} {two_rows_inspector})"
        );
    }
}

/// 右ペインの境界をつかんだまま、境の前後を 1 px ずつ往復させても、どのフレームでも欄の高さと並びがそろい、
/// ボタンは欄からはみ出さない。
#[test]
fn j21_no_frame_of_a_drag_across_the_border_width_overflows() {
    for pixels_per_point in SCALES {
        let mut fixture = selected_notes("acl-j21-drag", pixels_per_point);
        let threshold = fixture.one_row_side_width().round();
        fixture.drag_side_pane_to(threshold + 6.0);

        let start = must(fixture.app().layout().side_pane_handle, "side_pane_handle").center();
        fixture.harness.hover_at(start);
        fixture.harness.drag_at(start);
        fixture.harness.step();
        let (mut one_row, mut two_rows) = (0, 0);
        let inward = (0..=12).map(|step| step as f32);
        let back = (0..12).rev().map(|step| step as f32);
        for moved in inward.chain(back) {
            fixture.harness.hover_at(start + vec2(moved, 0.0));
            fixture.harness.step();
            let width = fixture.app().side_pane_width();
            let what = format!("表示倍率 {pixels_per_point}、幅 {width}");
            if fixture.correction_section().height() < 190.0 {
                fixture.assert_one_row(&what);
                one_row += 1;
            } else {
                fixture.assert_two_rows(&what);
                two_rows += 1;
            }
        }
        fixture.harness.drop_at(start);
        fixture.harness.run();
        assert!(
            one_row > 0 && two_rows > 0,
            "両方の並びを通る ({one_row} {two_rows})"
        );
    }
}

/// ウィンドウが低いと、欄は右ペインの中身の高さで切れ、上の欄は高さ 0 になる (負にならない)。
#[test]
fn j21_a_low_window_cuts_the_section_at_the_content_height() {
    let mut fixture = selected_notes("acl-j21-low", 1.0);
    let threshold = fixture.one_row_side_width();
    for (side_width, natural) in [(threshold + 1.0, 171.0), (threshold - 2.0, 209.0)] {
        fixture.drag_side_pane_to(side_width);
        let mut cut = 0;
        for window_height in [700.0, 400.0, 300.0, 250.0, 200.0, 150.0, 100.0] {
            fixture.make_taller(window_height);
            let what = format!("欄の高さ {natural}、ウィンドウの高さ {window_height}");
            let content = must(fixture.app().layout().inspector, "inspector");
            let section = fixture.correction_section();
            let expected = f32::min(natural, content.height());
            assert!(
                (section.height() - expected).abs() <= PIXEL_ROUNDING,
                "{what}: {section:?} {content:?}"
            );
            assert!(
                section.top() >= content.top() - PIXEL_ROUNDING,
                "{what}: {section:?} {content:?}"
            );
            if content.height() < natural {
                cut += 1;
            }
        }
        assert!(cut > 0, "欄が切れる高さを通る");
    }
}

// ---- J14: 「詳細」の強さのホバー ----

#[test]
fn j14_the_timing_strength_explains_itself_and_the_rate_does_not() {
    let mut fixture = selected_notes("acl-j14", 1.0);
    for (role, name, expected) in [
        (Role::Label, "タイミングの強さ", vec![TIMING_STRENGTH_HINT]),
        (Role::Slider, "タイミングの強さ", vec![TIMING_STRENGTH_HINT]),
        (Role::Label, "補正率", Vec::new()),
        (Role::Slider, "補正率", Vec::new()),
    ] {
        let pos = must_part(fixture.side_part(role, name)).0.center();
        assert_eq!(fixture.tooltip_lines(pos), expected, "{role:?} {name}");
    }
}
