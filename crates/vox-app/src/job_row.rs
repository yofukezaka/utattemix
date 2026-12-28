//! ステータス表示のジョブの行。 文が行に収まらないときは短くして、「キャンセル」をウィンドウの中に出す。

use eframe::egui::{
    self, Button, FontId, FontSelection, RichText, Sense, TextWrapMode, WidgetInfo, vec2,
};

use crate::theme;

const CANCEL_LABEL: &str = "キャンセル";
/// 「キャンセル」の左右の余白 (px)。 角は全体の Style の 18 で、高さの半分より大きいので、両端が丸くなる。
const CANCEL_PADDING: f32 = 12.0;
/// 「キャンセル」の高さは、この大きさの文字の行の高さに、上下の余白を足した値にする。 ボタンの文字の大きさを
/// 変えても、ボタンと行の高さは変わらない。
const CANCEL_HEIGHT_FONT_SIZE: f32 = 13.0;
const CANCEL_HEIGHT_MARGIN: f32 = 2.0;

/// 短くしない行の文。
pub fn full_line(head: &str, name: &str, percent: u8) -> String {
    format!("{head}: {name} {percent}%")
}

/// ジョブの行に出す文。
#[derive(Debug, PartialEq)]
pub enum JobRowText {
    /// 全文が収まる。
    Full,
    /// 短くした文。
    Shortened(String),
    /// 文を出さない (ボタンだけ)。
    Hidden,
}

/// 幅 `max_width` に入るジョブの行の文を決める。 `width_of` は文の幅を返す。
/// 上から順に、全文、名前の後ろを `…` にして進捗を残した文、`<頭>: <名前>` の後ろを `…` にした文、文なしを選ぶ。
/// ちょうど入る場合は収まる。
pub fn fit_job_row(
    head: &str,
    name: &str,
    percent: u8,
    max_width: f32,
    mut width_of: impl FnMut(&str) -> f32,
) -> JobRowText {
    let mut fits = |text: &str| width_of(text) <= max_width;
    if fits(&full_line(head, name, percent)) {
        return JobRowText::Full;
    }
    let mut name_ends = cut_points(name);
    name_ends.pop(); // 名前を全部残すと短くならない
    let keeping_percent = longest_fitting(
        &name_ends,
        |end| format!("{head}: {}… {percent}%", &name[..end]),
        &mut fits,
    );
    let shortened = keeping_percent.or_else(|| {
        let line = format!("{head}: {name}");
        longest_fitting(
            &cut_points(&line),
            |end| format!("{}…", &line[..end]),
            &mut fits,
        )
    });
    shortened.map_or(JobRowText::Hidden, JobRowText::Shortened)
}

/// `ends` (昇順) の位置で切った候補のうち、入る最も長いもの。 どれも入らなければ `None`。
fn longest_fitting(
    ends: &[usize],
    candidate: impl Fn(usize) -> String,
    fits: &mut impl FnMut(&str) -> bool,
) -> Option<String> {
    let count = ends.partition_point(|&end| fits(&candidate(end)));
    count.checked_sub(1).map(|last| candidate(ends[last]))
}

/// `text` を切ってよいバイト位置 (先頭と末尾を含む、昇順)。 結合文字、異体字セレクター、ZWJ でつないだ絵文字、
/// 肌の色、国旗の途中では切らない。 Unicode の規則の全部ではない
/// (docs/thoughts/2026-12-25-job-row-grapheme-boundary.md)。
fn cut_points(text: &str) -> Vec<usize> {
    let mut points = vec![0];
    let mut previous = None;
    // 直前まで続いている地域指示子の数。 国旗は先頭から 2 つずつで 1 組
    let mut regional_run = 0_usize;
    for (index, letter) in text.char_indices() {
        let regional = matches!(letter, '\u{1F1E6}'..='\u{1F1FF}');
        if let Some(previous) = previous {
            let joined = previous == '\u{200D}'
                || extends_previous(letter)
                || (regional && regional_run % 2 == 1);
            if !joined {
                points.push(index);
            }
        }
        regional_run = if regional { regional_run + 1 } else { 0 };
        previous = Some(letter);
    }
    if !text.is_empty() {
        points.push(text.len());
    }
    points
}

/// 前の文字と組になる文字か。
fn extends_previous(letter: char) -> bool {
    matches!(
        letter,
        '\u{0300}'..='\u{036F}'
            | '\u{0483}'..='\u{0489}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{200D}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{3099}'..='\u{309A}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
            | '\u{FF9E}'..='\u{FF9F}'
            | '\u{1F3FB}'..='\u{1F3FF}'
            | '\u{E0020}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// ジョブの行を 1 行で描く。 「キャンセル」が押されたら `true`。 `row_width` はパネルの中身の幅で、前の行が `ui` を
/// 広げても変わらないように、呼び出し側が先に取って渡す。
pub fn show_job_row(
    ui: &mut egui::Ui,
    head: &str,
    name: &str,
    percent: u8,
    row_width: f32,
) -> bool {
    theme::with_row_height(ui, theme::TEXT_ROW_HEIGHT, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = vec2(CANCEL_PADDING, 0.0);
            // egui はボタンの文字も文と同じ書体 (`Body`) で描く
            let button_width = text_width(ui, CANCEL_LABEL) + 2.0 * ui.spacing().button_padding.x;
            let max_width = row_width - ui.spacing().item_spacing.x - button_width;
            let fitted = fit_job_row(head, name, percent, max_width, |text| text_width(ui, text));
            let full = full_line(head, name, percent);
            match fitted {
                JobRowText::Full => {
                    ui.label(full);
                }
                JobRowText::Shortened(text) => show_shortened(ui, text, full),
                JobRowText::Hidden => describe_hidden(ui, &full),
            }
            let height = cancel_height(ui);
            let button = Button::new(CANCEL_LABEL).min_size(vec2(0.0, height));
            ui.add(button).clicked()
        })
        .inner
    })
}

/// 「キャンセル」の高さ。 文字の行の高さは、描くときと同じく画素に丸めた値を使う (`Fonts::row_height` は丸めない)。
fn cancel_height(ui: &egui::Ui) -> f32 {
    let font = FontId::proportional(CANCEL_HEIGHT_FONT_SIZE);
    let text = ui
        .painter()
        .layout_no_wrap(CANCEL_LABEL.to_owned(), font, theme::TEXT);
    text.size().y + 2.0 * CANCEL_HEIGHT_MARGIN
}

/// 描くときと同じ組み方をした、折り返さない文の幅。
fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    egui::WidgetText::from(text)
        .into_galley(
            ui,
            Some(TextWrapMode::Extend),
            f32::INFINITY,
            FontSelection::Default,
        )
        .size()
        .x
}

/// 短くした文 `text` を描く。 読み上げの値は全文 `full` にし、マウスを重ねると `full` を出す。
fn show_shortened(ui: &mut egui::Ui, text: String, full: String) {
    let response = ui.label(text);
    // 値だけを置き換える。 `widget_info` をもう一度呼ぶと、クリックのときに出来事が 2 回出る
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_value(full.as_str()));
    // `on_hover_text` は読み上げの説明も付けるので使わない
    response.on_hover_ui(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.label(RichText::new(full).size(theme::SMALL_TEXT_SIZE));
    });
}

/// 文を出さない行にも、読み上げの全文は残す。 カーソルを進めないので、ボタンは行の左端に来る。
fn describe_hidden(ui: &mut egui::Ui, full: &str) {
    let rect = egui::Rect::from_min_size(ui.cursor().min, vec2(0.0, ui.spacing().interact_size.y));
    let response = ui.interact(rect, ui.auto_id_with("job_row_text"), Sense::hover());
    response
        .widget_info(|| WidgetInfo::labeled(egui::accesskit::Role::Label, ui.is_enabled(), full));
}

#[cfg(test)]
mod tests {
    use eframe::egui::Shape;
    use eframe::egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::test_shapes::painted_shapes;

    /// 幅を 1 `char` = 10 px とする。
    fn fit(name: &str, max_width: f32) -> JobRowText {
        fit_job_row("書き出しています", name, 42, max_width, |text| {
            text.chars().count() as f32 * 10.0
        })
    }

    fn shortened(text: &str) -> JobRowText {
        JobRowText::Shortened(text.to_string())
    }

    /// `(幅, 期待値)` の表を確かめる。
    fn check(name: &str, cases: &[(f32, JobRowText)]) {
        for (max_width, expected) in cases {
            assert_eq!(
                &fit(name, *max_width),
                expected,
                "名前 {name:?}、幅 {max_width}"
            );
        }
    }

    #[test]
    fn the_name_is_shortened_first_and_then_the_line_as_the_width_shrinks() {
        check(
            "あいうえお",
            &[
                (190.0, JobRowText::Full),
                (189.0, shortened("書き出しています: あいう… 42%")),
                (160.0, shortened("書き出しています: あ… 42%")),
                (159.0, shortened("書き出しています: … 42%")),
                (150.0, shortened("書き出しています: … 42%")),
                (149.0, shortened("書き出しています: あいう…")),
                (100.0, shortened("書き出しています:…")),
                (10.0, shortened("…")),
                (9.9, JobRowText::Hidden),
                (0.0, JobRowText::Hidden),
                (-5.0, JobRowText::Hidden),
            ],
        );
    }

    #[test]
    fn a_one_letter_name_goes_straight_to_cutting_the_line() {
        check(
            "あ",
            &[
                (150.0, JobRowText::Full),
                (149.0, shortened("書き出しています: あ…")),
            ],
        );
    }

    #[test]
    fn an_empty_name_goes_straight_to_cutting_the_line() {
        check(
            "",
            &[
                (140.0, JobRowText::Full),
                (139.0, shortened("書き出しています: …")),
            ],
        );
    }

    #[test]
    fn a_name_with_the_separators_of_the_line_is_shortened_like_any_other() {
        check(
            "100%: a… b",
            &[
                (240.0, JobRowText::Full),
                (239.0, shortened("書き出しています: 100%: a…… 42%")),
            ],
        );
    }

    #[test]
    fn a_combining_mark_is_not_cut_from_its_letter() {
        check(
            "か\u{3099}き\u{3099}",
            &[
                (179.0, shortened("書き出しています: か\u{3099}… 42%")),
                (169.0, shortened("書き出しています: … 42%")),
            ],
        );
    }

    #[test]
    fn a_joined_emoji_is_not_cut() {
        check(
            "👩\u{200D}🎤あい",
            &[
                (189.0, shortened("書き出しています: 👩\u{200D}🎤… 42%")),
                (179.0, shortened("書き出しています: … 42%")),
            ],
        );
    }

    #[test]
    fn a_flag_is_not_cut_in_half() {
        check(
            "🇯🇵🇺🇸",
            &[
                (179.0, shortened("書き出しています: 🇯🇵… 42%")),
                (169.0, shortened("書き出しています: … 42%")),
            ],
        );
    }

    #[test]
    fn j24_the_hover_of_a_shortened_line_keeps_the_period_of_the_source_text() {
        const SENTENCE: &str = "Exporting the song is still running。";
        // egui の既定の書体には「。」がないので、足りない文字を許す (確かめるのは文字の形でなく、文の中身)
        let mut harness = Harness::builder().allow_missing_glyphs().build_ui(|ui| {
            show_shortened(ui, "Exporting…".to_string(), SENTENCE.to_string());
        });
        let pos = harness.get_by_role(Role::Label).rect().center();
        harness.hover_at(pos);
        for _ in 0..30 {
            harness.step();
        }
        let shown = painted_shapes(&harness)
            .into_iter()
            .filter(|shape| matches!(shape, Shape::Text(text) if text.galley.text() == SENTENCE))
            .count();
        assert_eq!(shown, 1);
    }

    #[test]
    fn a_skin_tone_is_not_cut_from_its_emoji() {
        check(
            "👍\u{1F3FD}あい",
            &[
                (179.0, shortened("書き出しています: 👍\u{1F3FD}… 42%")),
                (169.0, shortened("書き出しています: … 42%")),
            ],
        );
    }
}
