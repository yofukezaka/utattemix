//! ステータス表示のジョブの行の画面のテスト (feature doc
//! `docs/superpowers/specs/2026-12-25-f186-job-row-cancel-visible.md` の検証項目 J1〜J6、J8)。
//!
//! 比べる元と文の幅は、別の `Harness` に `ui.horizontal` の文とボタンを置いて測る (本番コードで計算しない)。
//! 画面の幅の 8 は文とボタンの間隔、16 はパネルの左右の余白。

use egui::accesskit::Role;
use egui::{OutputCommand, Rect, pos2};
use egui_kittest::HarnessBuilder;
use vox_core::{JobKind, JobStatus};

use super::fonts_layout::SCALES;
use super::*;
use crate::status::{self, ProjectStatus};
use crate::test_shapes::{near, painted_shapes};

const CANCEL: &str = "キャンセル";
const PROJECT_LINE: &str = "プロジェクト: p";
/// 何も短くならない画面の幅。
const WIDE: f32 = 4000.0;
const HEIGHT: f32 = 600.0;

/// ステータス表示に行を出すジョブの 7 種類と、行の文の頭。
const HEADS: [(JobKind, &str); 7] = [
    (JobKind::Load, "読み込み中"),
    (JobKind::OpenProject, "プロジェクトを開いています"),
    (JobKind::Relink, "再リンクしています"),
    (JobKind::Analyze, "解析しています"),
    (JobKind::AnalyzeKaraoke, "テンポとキーを判定しています"),
    (JobKind::AlignVocal, "歌い出しの位置を探しています"),
    (JobKind::Export, "書き出しています"),
];

fn job(id: u64, kind: JobKind, name: &str, percent: u8) -> JobStatus {
    JobStatus {
        id: JobId(id),
        kind,
        file_name: name.to_string(),
        percent,
    }
}

fn line(head: &str, name: &str, percent: u8) -> String {
    format!("{head}: {name} {percent}%")
}

/// アプリと同じフォントを読む `Harness` の組み立て。
fn builder<State>(pixels_per_point: f32) -> HarnessBuilder<State> {
    with_app_fonts(
        Harness::builder()
            .with_size(vec2(WIDE, HEIGHT))
            .with_pixels_per_point(pixels_per_point),
    )
}

/// アプリと同じく、画面いっぱいの根の `Ui` に下のパネルを置く (`Harness` の周りの余白を避ける)。
fn status_panel(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let screen = ui.ctx().content_rect();
    let mut root = ui.new_child(egui::UiBuilder::new().max_rect(screen));
    root.set_clip_rect(screen);
    egui::Panel::bottom("status").show(&mut root, add);
}

// ---- 比べる元 ----

struct Plain {
    text: String,
    label: Rect,
    button: Rect,
}

/// 文とボタン (左右の余白 12 px) を横に並べただけの画面。
struct Reference {
    harness: Harness<'static, Plain>,
}

impl Reference {
    fn new(pixels_per_point: f32) -> Self {
        let state = Plain {
            text: String::new(),
            label: Rect::NOTHING,
            button: Rect::NOTHING,
        };
        let harness = builder(pixels_per_point).build_ui_state(
            |ui, state: &mut Plain| {
                status_panel(ui, |ui| {
                    ui.label(PROJECT_LINE);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().button_padding.x = 12.0;
                        state.label = ui.label(&state.text).rect;
                        state.button = ui.button(CANCEL).rect;
                    });
                });
            },
            state,
        );
        Self { harness }
    }

    /// 画面の幅 `width` で `text` を描いた、文とボタンの矩形。
    fn draw(&mut self, text: &str, width: f32) -> (Rect, Rect) {
        self.harness.state_mut().text = text.to_string();
        self.harness.set_size(vec2(width, HEIGHT));
        self.harness.run_steps(2);
        (self.harness.state().label, self.harness.state().button)
    }

    /// 文 `text` とボタンがちょうど収まる画面の幅。
    fn screen_for(&mut self, text: &str) -> f32 {
        let (label, button) = self.draw(text, WIDE);
        label.width() + 8.0 + button.width() + 16.0
    }

    fn button_width(&mut self) -> f32 {
        self.draw("", WIDE).1.width()
    }
}

// ---- ジョブの行 ----

struct Shown {
    jobs: Vec<JobStatus>,
    cancelled: Vec<JobId>,
}

struct Rows {
    harness: Harness<'static, Shown>,
    width: f32,
}

impl Rows {
    fn new(pixels_per_point: f32) -> Self {
        let state = Shown {
            jobs: Vec::new(),
            cancelled: Vec::new(),
        };
        let harness = builder(pixels_per_point).build_ui_state(
            |ui, state: &mut Shown| {
                status_panel(ui, |ui| {
                    let project = ProjectStatus {
                        name: "p".to_string(),
                        dirty: false,
                        saving: None,
                        history_lost: false,
                        autosave: None,
                    };
                    let output = status::show(ui, &[], &state.jobs, &project, None, &[], None);
                    state.cancelled.extend(output.cancelled);
                });
            },
            state,
        );
        Self {
            harness,
            width: WIDE,
        }
    }

    fn set_jobs(&mut self, jobs: Vec<JobStatus>) {
        self.harness.state_mut().jobs = jobs;
        self.harness.run_steps(2);
    }

    /// ポインタを画面の外へ出してから、画面の幅を変える。
    fn resize(&mut self, width: f32) {
        self.width = width;
        self.harness.remove_cursor();
        self.harness.set_size(vec2(width, HEIGHT));
        self.harness.run_steps(2);
    }

    fn screen(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(self.width, HEIGHT))
    }

    /// 「キャンセル」の矩形。 上の行から順。
    fn buttons(&self) -> Vec<Rect> {
        let mut rects: Vec<Rect> = self
            .harness
            .query_all_by_role_and_label(Role::Button, CANCEL)
            .map(|node| node.rect())
            .collect();
        rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
        rects
    }

    /// 値が `value` の読み上げの文のノードの、矩形と説明。
    fn label_nodes(&self, value: &str) -> Vec<(Rect, Option<String>)> {
        self.harness
            .query_all_by_role(Role::Label)
            .filter(|node| node.value().as_deref() == Some(value))
            .map(|node| (node.rect(), node.accesskit_node().description()))
            .collect()
    }

    /// 描いた文字と、その行数。 プロジェクトの行とボタンの文字は除く。
    fn painted(&self) -> Vec<(String, usize)> {
        fn flatten(shape: &Shape, out: &mut Vec<(String, usize)>) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|s| flatten(s, out)),
                Shape::Text(text) => {
                    out.push((text.galley.text().to_string(), text.galley.rows.len()));
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &self.harness.output().shapes {
            flatten(&clipped.shape, &mut out);
        }
        out.retain(|(text, _)| text != PROJECT_LINE && text != CANCEL);
        out
    }

    /// ただ 1 つ描いた行の文。 2 行以上に折り返していないことも確かめる。
    fn painted_line(&self, case: &str) -> String {
        let painted = self.painted();
        assert_eq!(painted.len(), 1, "{case}: {painted:?}");
        assert_eq!(painted[0].1, 1, "{case}: 1 行 {painted:?}");
        painted[0].0.clone()
    }

    fn painted_count(&self, value: &str) -> usize {
        self.painted()
            .iter()
            .filter(|(text, _)| text == value)
            .count()
    }

    /// 上から `index` 番目の「キャンセル」を押して、やめると知らされたジョブを返す。
    fn click_cancel(&mut self, index: usize) -> Vec<JobId> {
        let center = self.buttons()[index].center();
        self.harness.hover_at(center);
        self.harness.drag_at(center);
        self.harness.drop_at(center);
        self.harness.run_steps(2);
        std::mem::take(&mut self.harness.state_mut().cancelled)
    }

    /// 1 件のジョブの「キャンセル」の全体が画面の中にあり、押すと `id` だけがやめられる。
    fn assert_cancel_works(&mut self, id: u64, case: &str) {
        let buttons = self.buttons();
        assert_eq!(buttons.len(), 1, "{case}");
        assert!(
            self.screen().contains_rect(buttons[0]),
            "{case}: ボタン {:?} が画面 {:?} の中",
            buttons[0],
            self.screen()
        );
        assert_eq!(self.click_cancel(0), vec![JobId(id)], "{case}");
    }

    fn hover(&mut self, pos: Pos2) {
        self.harness.hover_at(pos);
        self.harness.run_steps(10);
    }

    /// `rect` の左端から右端までドラッグしてコピーし、コピーされた文字を返す。
    fn drag_and_copy(&mut self, rect: Rect) -> Vec<String> {
        let start = pos2(rect.left() + 0.5, rect.center().y);
        let end = pos2(rect.right() - 0.5, rect.center().y);
        self.harness.hover_at(start);
        self.harness.drag_at(start);
        self.harness.hover_at(end);
        self.harness.drop_at(end);
        self.harness.run_steps(2);
        self.harness.event(Event::Copy);
        self.harness.step();
        self.harness
            .output()
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }
}

// ---- J1: 「キャンセル」はいつも画面の中にあり、押せる ----

#[test]
fn j1_the_cancel_button_stays_inside_the_window_for_every_job_and_name() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    let names = [
        "mix.wav".to_string(),
        "a".repeat(60),
        "a".repeat(150),
        "歌".repeat(100),
    ];
    for (kind, head) in HEADS {
        for name in &names {
            for percent in [0, 42, 100] {
                rows.set_jobs(vec![job(7, kind, name, percent)]);
                let exact = reference.screen_for(&line(head, name, percent));
                for width in [1920.0, 1280.0, 800.0, 400.0, exact, exact - 0.25] {
                    rows.resize(width);
                    let case = format!(
                        "{kind:?}、名前 {} 文字、{percent}%、幅 {width}",
                        name.chars().count()
                    );
                    rows.assert_cancel_works(7, &case);
                }
            }
        }
    }
}

#[test]
fn j1_the_cancel_button_stays_inside_the_window_at_a_scale_of_one_and_a_half() {
    let mut rows = Rows::new(1.5);
    let mut reference = Reference::new(1.5);
    let name = "a".repeat(150);
    for percent in [0, 42, 100] {
        rows.set_jobs(vec![job(7, JobKind::Export, &name, percent)]);
        let exact = reference.screen_for(&line("書き出しています", &name, percent));
        for width in [400.0, exact, exact - 0.25] {
            rows.resize(width);
            rows.assert_cancel_works(7, &format!("倍率 1.5、{percent}%、幅 {width}"));
        }
    }
}

/// ボタンの文字は `Body` の書体で描かれるので、`Body` だけを大きくしてもボタンは画面の中に残る。
#[test]
fn j1_the_cancel_button_stays_inside_the_window_when_only_the_body_text_is_larger() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    for ctx in [&rows.harness.ctx, &reference.harness.ctx] {
        ctx.all_styles_mut(|style| {
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(20.0));
        });
    }
    let name = "a".repeat(150);
    rows.set_jobs(vec![job(7, JobKind::Export, &name, 42)]);
    // 進捗を残す文がちょうど入る幅と、切り上がりのない幅
    let boundary = reference.screen_for("書き出しています: … 42%");
    for width in [boundary, 400.0, 800.0] {
        rows.resize(width);
        rows.assert_cancel_works(7, &format!("Body 20 px、幅 {width}"));
    }
}

// ---- J2: 名前を短くして、進捗を残す ----

/// `painted` が `<頭>: <名前の先頭>… 42%` で、名前をもう 1 文字残すと幅 `width` に入らない。
fn assert_longest_prefix(
    reference: &mut Reference,
    painted: &str,
    head: &str,
    name: &str,
    width: f32,
    case: &str,
) {
    let kept = painted
        .strip_prefix(&format!("{head}: "))
        .and_then(|rest| rest.strip_suffix("… 42%"));
    assert!(kept.is_some(), "{case}: 頭と進捗がある {painted:?}");
    let kept = kept.unwrap_or_default();
    assert!(
        name.starts_with(kept) && kept.len() < name.len(),
        "{case}: 名前の先頭だけが残る {painted:?}"
    );
    let longer: String = name.chars().take(kept.chars().count() + 1).collect();
    assert!(
        reference.screen_for(&format!("{head}: {longer}… 42%")) > width,
        "{case}: もう 1 文字は入らない {painted:?}"
    );
}

#[test]
fn j2_a_long_name_is_cut_at_the_longest_prefix_that_keeps_the_percent() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    for (kind, head) in HEADS {
        for name in ["歌".repeat(100), "100%: a… b".repeat(20)] {
            let full = line(head, &name, 42);
            rows.set_jobs(vec![job(1, kind, &name, 42)]);
            let exact = reference.screen_for(&full);
            rows.resize(exact);
            assert_eq!(rows.painted_line(&format!("{kind:?}")), full);

            for width in [exact - 0.25, 800.0, 400.0] {
                rows.resize(width);
                let case = format!("{kind:?}、幅 {width}");
                let painted = rows.painted_line(&case);
                assert_longest_prefix(&mut reference, &painted, head, &name, width, &case);
            }

            let first: String = name.chars().take(1).collect();
            let one_letter = format!("{head}: {first}… 42%");
            let width = reference.screen_for(&one_letter);
            rows.resize(width);
            assert_eq!(rows.painted_line(&format!("{kind:?}、1 文字")), one_letter);
            rows.resize(width - 0.25);
            assert_eq!(
                rows.painted_line(&format!("{kind:?}、0 文字")),
                format!("{head}: … 42%")
            );
        }
    }
}

// ---- J3: 短くなった行にマウスを重ねると全文が出る ----

#[test]
fn j3_only_a_shortened_line_shows_the_whole_line_on_hover() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    let name = "歌".repeat(100);
    let full = line("書き出しています", &name, 42);
    rows.set_jobs(vec![job(1, JobKind::Export, &name, 42)]);
    let exact = reference.screen_for(&full);
    let dots = reference.screen_for("…");

    // (a) は全文を描いたままで、増えない
    rows.resize(exact);
    assert_eq!(rows.painted_count(&full), 1, "(a) ホバー前");
    rows.hover(rows.label_nodes(&full)[0].0.center());
    assert_eq!(rows.painted_count(&full), 1, "(a) ホバー");

    // (b) と (c)
    for (stage, width) in [("(b)", exact - 0.25), ("(c)", dots)] {
        rows.resize(width);
        assert_eq!(rows.painted_count(&full), 0, "{stage} ホバー前");
        rows.hover(rows.label_nodes(&full)[0].0.center());
        assert_eq!(rows.painted_count(&full), 1, "{stage} ホバー");
    }

    // (d) は行の左端にもボタンにも出ない
    rows.resize(dots - 0.25);
    let button = rows.buttons()[0];
    for (place, pos) in [
        ("行の左端", pos2(8.0, button.center().y)),
        ("ボタン", button.center()),
    ] {
        rows.hover(pos);
        assert_eq!(rows.painted_count(&full), 0, "(d) {place}にホバー");
    }
}

// ---- J4: 収まるときは直す前と同じ ----

#[test]
fn j4_a_line_that_fits_is_drawn_where_it_was_before() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    for (kind, head) in HEADS {
        for name in ["mix.wav".to_string(), "a".repeat(60)] {
            let full = line(head, &name, 42);
            rows.set_jobs(vec![job(1, kind, &name, 42)]);
            for width in [reference.screen_for(&full), 1280.0] {
                let case = format!("{kind:?}、名前 {name}、幅 {width}");
                let (label, button) = reference.draw(&full, width);
                rows.resize(width);
                assert_eq!(rows.painted_line(&case), full, "{case}");
                let labels = rows.label_nodes(&full);
                assert_eq!(labels.len(), 1, "{case}");
                assert_eq!(labels[0].0, label, "{case}: 文");
                assert_eq!(rows.buttons(), vec![button], "{case}: ボタン");
            }
        }
    }
}

// ---- J5: 極端に狭いときは文を削る ----

#[test]
fn j5_a_very_narrow_window_cuts_the_line_and_then_leaves_only_the_button() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    let name = "a".repeat(150);
    let dots = reference.screen_for("…");
    let button_only = reference.button_width() + 16.0;
    for (kind, head) in HEADS {
        rows.set_jobs(vec![job(5, kind, &name, 42)]);
        rows.resize(1920.0);
        let wide = rows.buttons()[0];
        let kept_percent = format!("{head}: … 42%");
        let width_with_percent = reference.screen_for(&kept_percent);
        for width in [
            width_with_percent,
            width_with_percent - 0.25,
            dots,
            dots - 0.25,
            button_only,
        ] {
            let case = format!("{kind:?}、幅 {width}");
            rows.resize(width);
            if width == width_with_percent {
                assert_eq!(rows.painted_line(&case), kept_percent, "{case}");
            } else if width == width_with_percent - 0.25 {
                let painted = rows.painted_line(&case);
                assert!(
                    painted.starts_with(head)
                        && painted.ends_with('…')
                        && !painted.contains('%')
                        && !painted.contains("42"),
                    "{case}: 進捗を一部も出さない {painted:?}"
                );
            } else if width == dots {
                assert_eq!(rows.painted_line(&case), "…", "{case}");
            } else {
                assert_eq!(rows.painted(), Vec::new(), "{case}: 文を描かない");
                assert_eq!(rows.buttons()[0].left(), 8.0, "{case}");
            }
            let button = rows.buttons()[0];
            assert_eq!(
                (button.top(), button.bottom()),
                (wide.top(), wide.bottom()),
                "{case}: ボタンの高さと行の高さ"
            );
            rows.assert_cancel_works(5, &case);
        }
    }
}

// ---- J6: ジョブが 2 つ以上 ----

#[test]
fn j6_a_long_row_does_not_push_the_buttons_of_the_rows_after_it() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    let long = "歌".repeat(200);
    let other = "a".repeat(150);
    let fulls = [
        line("書き出しています", &long, 42),
        line("読み込み中", "mix.wav", 42),
        line("解析しています", &other, 42),
    ];
    rows.set_jobs(vec![
        job(1, JobKind::Export, &long, 42),
        job(2, JobKind::Load, "mix.wav", 42),
        job(3, JobKind::Analyze, &other, 42),
    ]);

    rows.resize(500.0);
    let buttons = rows.buttons();
    assert_eq!(buttons.len(), 3);
    for button in buttons {
        assert!(rows.screen().contains_rect(button), "{button:?}");
    }
    assert_eq!(rows.painted_count(&fulls[1]), 1, "収まる行は短くならない");
    for (index, id) in [(1, 2), (0, 1), (2, 3)] {
        assert_eq!(rows.click_cancel(index), vec![JobId(id)], "{index} 行目");
    }

    rows.resize(reference.button_width() + 16.0 - 4.0);
    let lefts: Vec<f32> = rows.buttons().iter().map(|button| button.left()).collect();
    assert_eq!(lefts, vec![8.0, 8.0, 8.0]);
    assert_eq!(
        rows.painted(),
        Vec::new(),
        "文も id の重なりの警告も描かない"
    );
    // 文のない行も、行ごとに別の id を持つ。 egui の重なりの警告は操作を受けない部品には出ないので、
    // id が重なると 1 つになる読み上げのノードで確かめる
    for full in &fulls {
        assert_eq!(rows.label_nodes(full).len(), 1, "{full}");
    }
}

// ---- J8: 読み上げとコピー ----

#[test]
fn j8_every_stage_is_read_as_the_whole_line_without_a_description() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    let name = "歌".repeat(100);
    for (kind, head) in HEADS {
        let full = line(head, &name, 42);
        rows.set_jobs(vec![job(1, kind, &name, 42)]);
        let exact = reference.screen_for(&full);
        let dots = reference.screen_for("…");
        for (stage, width) in [
            ("(a)", exact),
            ("(b)", exact - 0.25),
            ("(c)", dots),
            ("(d)", dots - 0.25),
        ] {
            rows.resize(width);
            let descriptions: Vec<Option<String>> = rows
                .label_nodes(&full)
                .into_iter()
                .map(|(_, description)| description)
                .collect();
            assert_eq!(descriptions, vec![None], "{kind:?} {stage}");
        }
    }
}

#[test]
fn j8_copying_a_shortened_line_gives_the_text_as_drawn() {
    let mut rows = Rows::new(1.0);
    let mut reference = Reference::new(1.0);
    let name = "歌".repeat(100);
    let full = line("書き出しています", &name, 42);
    rows.set_jobs(vec![job(1, JobKind::Export, &name, 42)]);
    let exact = reference.screen_for(&full);
    let cut_line = reference.screen_for("書き出しています:…");
    let dots = reference.screen_for("…");
    for (stage, width) in [
        ("(b)", exact - 0.25),
        ("(c)", cut_line),
        ("(c) の `…`", dots),
    ] {
        rows.resize(width);
        let painted = rows.painted_line(stage);
        assert_ne!(painted, full, "{stage}");
        let labels = rows.label_nodes(&full);
        assert_eq!(labels.len(), 1, "{stage}");
        assert_eq!(rows.drag_and_copy(labels[0].0), vec![painted], "{stage}");
    }
}

// ---- R3: 「キャンセル」の余白と形 ----

#[test]
fn r3_the_cancel_button_has_12_px_margins_round_ends_and_the_whole_text() {
    for pixels_per_point in SCALES {
        for (style, restyle) in COMMON_STYLES {
            let what = format!("表示倍率 {pixels_per_point}、{style}");
            let mut rows = Rows::new(pixels_per_point);
            restyle(&rows.harness.ctx);
            rows.set_jobs(vec![job(1, JobKind::Export, "mix.wav", 42)]);
            rows.resize(1280.0);
            let button = rows.buttons()[0];
            let shapes = painted_shapes(&rows.harness);
            let texts: Vec<_> = shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Text(text) if text.galley.text() == CANCEL => Some(text),
                    _ => None,
                })
                .collect();
            assert_eq!(texts.len(), 1, "{what}: 文字");
            let text = texts[0];
            let left = text.pos.x - button.left();
            assert!((left - 12.0).abs() <= 0.5, "{what}: 左の余白 {left}");
            let padding = button.width() - text.galley.size().x;
            assert!(
                (padding - 24.0).abs() <= 0.5,
                "{what}: 左右の余白の和 {padding}"
            );
            assert!(!text.galley.elided, "{what}: 省かない");
            assert!(
                text.galley.size().y <= button.height(),
                "{what}: 文字の高さ {} {button:?}",
                text.galley.size().y
            );
            let center = text.pos.y + text.galley.size().y / 2.0;
            assert!(
                (center - button.center().y).abs() <= 1.0,
                "{what}: 縦の中央"
            );
            // 背景の角が高さの半分以上なら、両端が丸い
            let corners: Vec<egui::CornerRadius> = shapes
                .iter()
                .filter_map(|shape| match shape {
                    Shape::Rect(shape) if near(shape.rect, button) => Some(shape.corner_radius),
                    _ => None,
                })
                .collect();
            assert_eq!(corners.len(), 1, "{what}: 背景 {corners:?}");
            let corner = corners[0];
            assert!(
                [corner.nw, corner.ne, corner.sw, corner.se]
                    .into_iter()
                    .all(|radius| f32::from(radius) >= button.height() / 2.0),
                "{what}: 角 {corner:?}"
            );
        }
    }
}
