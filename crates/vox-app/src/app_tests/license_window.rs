//! 「ライセンス表記」ウィンドウの画面のテスト (feature doc f151 の N7・N8)。

use egui::accesskit::Role;
use egui::{Key, MouseWheelSource, TouchPhase};

use super::*;
use crate::license_window::LicenseWindow;

const TITLE: &str = "ライセンス表記";
/// 行を折り返す幅 (px)。 本文の幅 640 px から、浮いて重なるスクロールバーの分を除いた幅。
const WRAP_WIDTH: f32 = 628.0;

/// リポジトリに置いた一覧の文書 (改行を LF にそろえたもの)。
fn notices_document() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../THIRD-PARTY-NOTICES.txt");
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// 開いている「ライセンス表記」ウィンドウの領域。
fn window_rects<State>(harness: &Harness<'_, State>) -> Vec<egui::Rect> {
    harness
        .root()
        .children_recursive()
        .filter(|node| {
            let access = node.accesskit_node();
            access.role() == Role::Window
                && access.parent().is_some()
                && access.label().as_deref() == Some(TITLE)
        })
        .map(|node| node.rect())
        .collect()
}

/// ウィンドウの中のラベルの領域 (上から)。
fn label_rects<State>(harness: &Harness<'_, State>) -> Vec<egui::Rect> {
    let mut rects: Vec<egui::Rect> = harness
        .root()
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Label && in_window(node))
        .map(|node| node.rect())
        .collect();
    rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
    rects
}

/// ウィンドウの中で、切り取られずに見えている文字 (上から)。 題と空の行は除く。
fn visible_rows<State>(harness: &Harness<'_, State>) -> Vec<String> {
    /// 上端、描いた範囲、切り抜きの範囲、文字。
    type Painted = (f32, egui::Rect, egui::Rect, String);
    fn collect(shape: &Shape, clip: egui::Rect, out: &mut Vec<Painted>) {
        match shape {
            Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, clip, out)),
            Shape::Text(text) => {
                let rect = text.visual_bounding_rect();
                if clip.contains(rect.center()) {
                    out.push((rect.top(), rect, clip, text.galley.text().to_string()));
                }
            }
            _ => {}
        }
    }
    let windows = window_rects(harness);
    assert_eq!(windows.len(), 1, "ウィンドウが 1 つ開いている");
    let mut texts = Vec::new();
    for clipped in &harness.output().shapes {
        collect(&clipped.shape, clipped.clip_rect, &mut texts);
    }
    // ウィンドウの後ろの画面の文字 (拡大・縮小の記号など) は数えない。 ウィンドウの中の文字は、切り抜きの範囲も
    // ウィンドウの中にある
    let inside = windows[0].expand(8.0);
    texts.retain(|(_, rect, clip, text)| {
        windows[0].contains(rect.center())
            && inside.contains_rect(*clip)
            && !text.is_empty()
            && text != TITLE
    });
    texts.sort_by(|a, b| a.0.total_cmp(&b.0));
    texts.into_iter().map(|(_, _, _, text)| text).collect()
}

/// ウィンドウの上で、手前 (下) に向けて大きくホイールを回し、末尾まで進める。
fn scroll_to_end<State>(harness: &mut Harness<'_, State>) {
    scroll_down(harness, 1.0e7);
}

/// ウィンドウの上で、手前 (下) に向けて `distance` px ぶんホイールを回す。
fn scroll_down<State>(harness: &mut Harness<'_, State>, distance: f32) {
    let windows = window_rects(harness);
    assert_eq!(windows.len(), 1, "ウィンドウが 1 つ開いている");
    let center = windows[0].center();
    harness.hover_at(center);
    harness.run_steps(2);
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -distance),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    });
    harness.run_steps(60);
}

/// ウィンドウだけを開いた画面。 フォントはアプリと同じものを使う。
fn window_harness(text: &'static str) -> Harness<'static, LicenseWindow> {
    let builder = with_app_fonts(Harness::builder().with_size(INITIAL_SIZE));
    let mut window = LicenseWindow::new(text);
    window.open();
    let mut harness = builder.build_ui_state(
        |ui, window: &mut LicenseWindow| {
            // アプリと同じく、最初の描画の前から全体の Style を当てる (行の折り返しは、最初の描画の文字の大きさで決まる)
            crate::theme::apply(ui.ctx());
            window.show(ui.ctx());
        },
        window,
    );
    harness.run();
    harness
}

impl Fixture {
    #[track_caller]
    fn choose_license(&mut self) {
        self.click_menu("ヘルプ");
        self.press(TITLE);
    }

    /// 折り返した行が、どれも折り返しの幅に収まることを確かめる。
    fn assert_rows_fit_the_wrap_width(&self) {
        let ctx = &self.harness.ctx;
        let font_id = egui::TextStyle::Body.resolve(&ctx.global_style());
        let rows = self.app().license_window().rows();
        assert!(rows.len() > 1000, "行の数: {}", rows.len());
        let too_wide: Vec<(f32, &str)> = ctx.fonts_mut(|fonts| {
            rows.iter()
                .map(|row| {
                    let galley =
                        fonts.layout_no_wrap(row.to_string(), font_id.clone(), Color32::WHITE);
                    (galley.size().x, *row)
                })
                .filter(|(width, _)| *width > WRAP_WIDTH)
                .collect()
        });
        assert_eq!(too_wide, [], "幅が {WRAP_WIDTH} px を超える行");
    }
}

// ---- N7: 開くと、埋め込んだ文書が出る ----

#[test]
fn n7_the_menu_opens_one_window_that_starts_at_the_first_line() {
    let mut fixture = Fixture::new("lw-n7-open");
    assert_eq!(window_rects(&fixture.harness).len(), 0);

    fixture.choose_license();
    assert_eq!(window_rects(&fixture.harness).len(), 1);
    let visible = visible_rows(&fixture.harness);
    assert!(visible.len() >= 15, "見えている行: {visible:?}");
    assert_eq!(
        visible[0],
        "Utattemix は MIT ライセンスのソフトウェアです。"
    );
    let rows: Vec<&str> = fixture
        .app()
        .license_window()
        .rows()
        .iter()
        .copied()
        .filter(|row| !row.is_empty())
        .collect();
    assert_eq!(visible, rows[..visible.len()]);

    // 開いているときにもう一度選んでも、ウィンドウは 1 つ
    fixture.choose_license();
    assert_eq!(window_rects(&fixture.harness).len(), 1);

    fixture.click_button("Close window");
    assert_eq!(window_rects(&fixture.harness).len(), 0);
}

#[test]
fn n7_scrolling_to_the_end_shows_the_last_line() {
    let mut fixture = Fixture::new("lw-n7-end");
    fixture.choose_license();
    scroll_to_end(&mut fixture.harness);

    let visible = visible_rows(&fixture.harness);
    assert!(visible.len() >= 15, "見えている行: {visible:?}");
    let rows: Vec<&str> = fixture
        .app()
        .license_window()
        .rows()
        .iter()
        .copied()
        .filter(|row| !row.is_empty())
        .collect();
    assert_eq!(visible, rows[rows.len() - visible.len()..]);
    let document = notices_document();
    let last_line = document.lines().last().unwrap();
    assert!(
        last_line.ends_with(visible.last().unwrap().as_str()),
        "文書の最後の行: {last_line:?}、見えている最後の行: {:?}",
        visible.last()
    );
}

#[test]
fn n7_the_rows_join_to_the_embedded_document() {
    let mut fixture = Fixture::new("lw-n7-join");
    fixture.choose_license();
    let document = notices_document();
    let mut rows = fixture.app().license_window().rows().iter();
    // 文書の 1 行ごとに、折り返した行をつなぐと元の行になる
    for line in document.lines() {
        let mut joined = rows.next().copied().unwrap_or("(行がない)").to_string();
        while joined.len() < line.len() {
            joined.push_str(rows.next().copied().unwrap_or("(行がない)"));
        }
        assert_eq!(joined, line);
    }
    assert_eq!(rows.next(), None);
}

#[test]
fn n7_no_row_is_wider_than_the_body() {
    let mut fixture = Fixture::new("lw-n7-width");
    fixture.choose_license();
    fixture.assert_rows_fit_the_wrap_width();

    // 拡大率を変えても収まる (行を作り直すことは、ユニットテストが確かめる)
    for pixels_per_point in [1.25, 1.5, 2.0] {
        fixture.harness.set_pixels_per_point(pixels_per_point);
        fixture.harness.run();
        fixture.assert_rows_fit_the_wrap_width();
    }
}

/// 1 文字ずつの幅の和は折り返しの幅に収まるが、組むと超える行。 組むと和より広くなる 2 文字 (正のカーニング) を並べ、
/// 残りを `.` で埋める。 本文の書体にそのような組がなければ `None`。
fn line_shaped_wider_than_the_body(ctx: &egui::Context) -> Option<String> {
    let font_id = egui::TextStyle::Body.resolve(&ctx.global_style());
    // 空白は含めない (空白の後で切る扱いが入らないように)
    let characters: Vec<char> = ('!'..='~').chain('¡'..='ÿ').collect();
    ctx.fonts_mut(|fonts| {
        let width_of = |fonts: &mut egui::epaint::FontsView<'_>, text: &str| {
            fonts
                .layout_no_wrap(text.to_owned(), font_id.clone(), Color32::WHITE)
                .size()
                .x
        };
        let sum_of = |fonts: &mut egui::epaint::FontsView<'_>, text: &str| -> f32 {
            text.chars().map(|c| fonts.glyph_width(&font_id, c)).sum()
        };
        for &first in &characters {
            for &second in &characters {
                let pair: String = [first, second].iter().collect();
                let sum = sum_of(fonts, &pair);
                if sum <= 0.0 || width_of(fonts, &pair) <= sum + 0.1 {
                    continue;
                }
                let mut line = pair.repeat((WRAP_WIDTH / sum) as usize);
                loop {
                    let longer = format!("{line}.");
                    if sum_of(fonts, &longer) > WRAP_WIDTH {
                        break;
                    }
                    line = longer;
                }
                if sum_of(fonts, &line) <= WRAP_WIDTH && width_of(fonts, &line) > WRAP_WIDTH {
                    return Some(line);
                }
            }
        }
        None
    })
}

#[test]
fn n7_a_line_that_is_wider_when_shaped_is_wrapped_within_the_body() {
    const TEST: &str = "n7_a_line_that_is_wider_when_shaped_is_wrapped_within_the_body";
    if !fonts::default_font_dir().join("segoeui.ttf").is_file() {
        eprintln!("SKIP {TEST}: segoeui.ttf がない");
        return;
    }
    let Some(line) = line_shaped_wider_than_the_body(&window_harness("").ctx) else {
        eprintln!("SKIP {TEST}: segoeui.ttf に、組むと広くなる 2 文字の組がない");
        return;
    };
    let harness = window_harness(Box::leak(line.clone().into_boxed_str()));
    let rows = harness.state().rows();
    assert_eq!(rows.concat(), line);
    let font_id = egui::TextStyle::Body.resolve(&harness.ctx.global_style());
    let widths: Vec<f32> = harness.ctx.fonts_mut(|fonts| {
        rows.iter()
            .map(|row| {
                let galley = fonts.layout_no_wrap(row.to_string(), font_id.clone(), Color32::WHITE);
                galley.size().x
            })
            .collect()
    });
    assert!(
        widths.iter().all(|width| *width <= WRAP_WIDTH),
        "行の幅 {widths:?} は {WRAP_WIDTH} px 以下 (行: {rows:?})"
    );
}

#[test]
fn the_body_is_640_px_wide_and_at_most_480_px_high() {
    let document: &'static str = Box::leak(notices_document().into_boxed_str());
    let harness = window_harness(document);
    let windows = window_rects(&harness);
    assert_eq!(windows.len(), 1, "ウィンドウが 1 つ開いている");
    // ウィンドウは、本文の外に、線の 1 px と余白の 24 px、題の行、題と本文の間の 16 px を持つ
    let size = windows[0].size();
    assert!((size.x - 690.0).abs() < 0.1, "ウィンドウの幅: {}", size.x);
    let height = 480.0 + 66.0 + text_row_height(&harness.ctx, 16.0);
    assert!(
        (size.y - height).abs() <= 0.5,
        "ウィンドウの高さ: {} は {height} のはず",
        size.y
    );
}

#[test]
fn a_low_screen_shrinks_the_body_and_the_end_is_still_reachable() {
    let document: &'static str = Box::leak(notices_document().into_boxed_str());
    let mut harness = window_harness(document);
    harness.set_size(egui::vec2(800.0, 300.0));
    harness.run_steps(10);
    let windows = window_rects(&harness);
    assert_eq!(windows.len(), 1, "ウィンドウが 1 つ開いている");
    assert!(
        windows[0].top() >= 0.0 && windows[0].bottom() <= 300.0,
        "画面に収まる: {:?}",
        windows[0]
    );

    scroll_to_end(&mut harness);
    let visible = visible_rows(&harness);
    let last_line = document.lines().last().unwrap();
    assert!(
        visible
            .last()
            .is_some_and(|row| last_line.ends_with(row.as_str())),
        "見えている行: {visible:?}"
    );
}

#[test]
fn every_row_has_the_same_height() {
    let harness = window_harness(
        "English only\n日本語だけの行\n\n混在する line の行\n記号 ▾ ▸ © ł —\nabc\n\n\nあいう\n",
    );
    let rects = label_rects(&harness);
    assert_eq!(rects.len(), 9);
    let step = rects[1].top() - rects[0].top();
    for pair in rects.windows(2) {
        assert!(
            (pair[1].top() - pair[0].top() - step).abs() < 0.01
                && (pair[1].height() - pair[0].height()).abs() < 0.01,
            "行の間隔と高さ: {rects:?}"
        );
    }
}

#[test]
fn a_far_row_is_where_its_number_of_rows_from_the_top_puts_it() {
    // 送る行の高さと、描く行の高さが違うと、先頭から遠い行ほど位置がずれる。 文字の高さは拡大率で丸め方が変わる
    let numbered: String = (0..5000).map(|number| format!("行 {number}\n")).collect();
    let numbered: &'static str = Box::leak(numbered.into_boxed_str());
    for pixels_per_point in [1.0, 1.25, 1.5] {
        let mut harness = window_harness(numbered);
        harness.set_pixels_per_point(pixels_per_point);
        harness.run_steps(10);
        let rects = label_rects(&harness);
        let pitch = rects[1].top() - rects[0].top();
        scroll_down(&mut harness, pitch * 3000.0);
        assert_eq!(
            visible_rows(&harness).first().map(String::as_str),
            Some("行 3000"),
            "拡大率: {pixels_per_point}"
        );
    }
}

// ---- N8: 開いたまま使える ----

#[test]
fn n8_the_number_of_drawn_rows_does_not_depend_on_the_length() {
    let document = notices_document();
    let long: &'static str = Box::leak(document.repeat(10).into_boxed_str());
    let short: &'static str = Box::leak(document.into_boxed_str());

    let short_rows = label_rects(&window_harness(short)).len();
    let long_rows = label_rects(&window_harness(long)).len();
    assert_eq!(short_rows, long_rows);
    assert!((15..60).contains(&short_rows), "描く行の数: {short_rows}");
}

#[test]
fn n8_playback_and_note_editing_work_while_the_window_is_open() {
    let mut fixture = Fixture::vocal_fixture("lw-n8-edit");
    fixture.choose_license();

    assert!(!fixture.session().is_playing());
    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    assert!(fixture.session().is_playing());
    fixture.harness.key_press(Key::Space);
    fixture.harness.run_steps(3);
    fixture.settle();
    assert!(!fixture.session().is_playing());

    fixture.harness.key_press_modifiers(CTRL, Key::A);
    fixture.harness.run_steps(3);
    fixture.harness.key_press(Key::Delete);
    fixture.harness.run_steps(3);
    let muted: Vec<bool> = fixture.session().document().tracks()[0]
        .analysis
        .iter()
        .flat_map(|analysis| analysis.phrases.iter())
        .flat_map(|phrase| phrase.notes().iter())
        .map(|note| note.muted)
        .collect();
    assert_eq!(muted, [true, true]);
    assert_eq!(window_rects(&fixture.harness).len(), 1);
}

#[test]
fn n8_the_window_stays_after_new_and_open() {
    let mut fixture = Fixture::new("lw-n8-project");
    fixture.load_a();
    let saved = fixture.save_as("lw");
    fixture.choose_license();

    fixture.file_item("新規プロジェクト");
    fixture.wait_reopen();
    assert_eq!(fixture.track_count(), 0);
    assert_eq!(window_rects(&fixture.harness).len(), 1);

    fixture.dialog.push_folder(Some(saved));
    fixture.file_item("開く…");
    fixture.wait_jobs_and_reopen();
    assert_eq!(fixture.track_count(), 1);
    assert_eq!(window_rects(&fixture.harness).len(), 1);
}
