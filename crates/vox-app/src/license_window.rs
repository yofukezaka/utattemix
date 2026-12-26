//! 「ライセンス表記」ウィンドウ。 実行ファイルに埋め込んだ `THIRD-PARTY-NOTICES.txt` (一覧の文書) をそのまま出す。
//!
//! 文書は長いので、本文の幅に合わせた折り返しは開いたときに 1 度だけ計算して持ち続け、見えている行だけを描く。
//! 折り返しは、egui を持たない純粋な関数 (`wrap_line`) で行う。

use std::cell::RefCell;

use eframe::egui::{self, emath::GuiRounding as _};

use crate::theme;

/// ウィンドウの題。
const TITLE: &str = "ライセンス表記";
/// 本文の幅 (px)。
const BODY_WIDTH: f32 = 640.0;
/// 行を折り返す幅 (px)。 スクロールバーは本文に浮いて重なる (太くなると 10 px) ので、その分を本文の幅から除く。
const WRAP_WIDTH: f32 = 628.0;
/// 本文の高さの上限 (px)。 超える分はスクロールする。
const BODY_MAX_HEIGHT: f32 = 480.0;
/// ウィンドウの高さ (題の行と余白を含む) の初めの値。 egui の既定 (420 px) のままだと、本文が `BODY_MAX_HEIGHT` に届かない。
const WINDOW_DEFAULT_HEIGHT: f32 = BODY_MAX_HEIGHT + 100.0;

/// リポジトリの直下の一覧の文書。
static NOTICES: &str = include_str!("../../../THIRD-PARTY-NOTICES.txt");

/// ウィンドウの表示状態と、出す文書、その折り返した行。
pub struct LicenseWindow {
    text: &'static str,
    open: bool,
    wrapped: WrappedText,
}

impl Default for LicenseWindow {
    fn default() -> Self {
        Self::new(NOTICES)
    }
}

impl LicenseWindow {
    /// `text` を出す、閉じたウィンドウ。
    pub fn new(text: &'static str) -> Self {
        Self {
            text,
            open: false,
            wrapped: WrappedText::default(),
        }
    }

    /// 「ヘルプ」>「ライセンス表記」を選んだとき。 すでに開いていても、ウィンドウは 1 つのまま。
    pub fn open(&mut self) {
        self.open = true;
    }

    /// ウィンドウを描く。 閉じていれば何もしない。
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        let window = egui::Window::new(TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .default_height(WINDOW_DEFAULT_HEIGHT);
        theme::show_window(window, ctx, |ui| self.show_body(ui));
        self.open = open;
    }

    /// 本文を描く。 どの行も同じ高さの 1 行で、見えている行だけを描く。
    fn show_body(&mut self, ui: &mut egui::Ui) {
        let font_id = egui::TextStyle::Body.resolve(ui.style());
        let pixels_per_point = ui.pixels_per_point();
        let text = self.text;
        let (rows, row_height) = ui.fonts_mut(|fonts| {
            // 1 文字の幅を測る関数と、組んだ行の幅を測る関数の両方が `fonts` を書き換えるので、`RefCell` で貸し分ける
            let fonts = RefCell::new(fonts);
            let rows = self.wrapped.rows(
                text,
                pixels_per_point,
                |c| fonts.borrow_mut().glyph_width(&font_id, c),
                |row| {
                    let galley = fonts.borrow_mut().layout_no_wrap(
                        row.to_owned(),
                        font_id.clone(),
                        egui::Color32::WHITE,
                    );
                    galley.size().x
                },
            );
            // `show_rows` に渡す高さは、ラベルが実際に取る高さにそろえる。 書体の行の高さは、置くときに物理ピクセルと
            // 画面の座標の刻みに丸められ、そのまま渡すと、先頭から遠い行ほど位置がずれる
            let empty = fonts.into_inner().layout_no_wrap(
                String::new(),
                font_id.clone(),
                egui::Color32::WHITE,
            );
            (rows, empty.size().y.round_ui())
        });
        egui::ScrollArea::vertical()
            .max_height(BODY_MAX_HEIGHT)
            .show_rows(ui, row_height, rows.len(), |ui, visible| {
                // 見えている行の長さで、ウィンドウの幅が変わらないようにする
                ui.set_min_width(BODY_WIDTH);
                for row in &rows[visible] {
                    ui.add(egui::Label::new(*row).extend());
                }
            });
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[&'static str] {
        &self.wrapped.rows
    }
}

/// `line` を、組んだ幅が `max_width` を超えない行に分ける。 `char_width` は 1 文字の幅、`row_width` は組んだ行の幅。
/// 行の中の最後の空白の後で切り、空白がなければ文字の間で切る。 分けた行をつなぐと `line` に戻る。
/// 1 文字で `max_width` を超える文字は、その文字だけで 1 行にする。
///
/// 字の組み合わせによって、組んだ行は 1 文字ずつの幅の和より広くなることがある。 和で切った行が超えたら、
/// 超えた分だけ和の上限を下げて、同じ行を切り直す。
pub fn wrap_line(
    line: &str,
    max_width: f32,
    mut char_width: impl FnMut(char) -> f32,
    mut row_width: impl FnMut(&str) -> f32,
) -> Vec<&str> {
    let mut rows = Vec::new();
    let mut rest = line;
    loop {
        let mut limit = max_width;
        let mut max_end = rest.len();
        let end = loop {
            let end = first_row_end(rest, limit, max_end, &mut char_width);
            let row = &rest[..end];
            let excess = row_width(row) - max_width;
            let last_char_start = row.char_indices().next_back().map_or(0, |(index, _)| index);
            // 1 文字の行は、これ以上短くできない
            if excess <= 0.0 || last_char_start == 0 {
                break end;
            }
            limit -= excess;
            // 上限を下げた量が小さくても、切り直すたびに 1 文字以上短くして、必ず終わらせる
            max_end = last_char_start;
        };
        let (row, remainder) = rest.split_at(end);
        rows.push(row);
        rest = remainder;
        if rest.is_empty() {
            return rows;
        }
    }
}

/// `text` の最初の行の終わりのバイト位置。 行は、1 文字の幅の和が `max_width` を超えず、`max_end` バイトより
/// 長くならない。 最初の 1 文字は、どちらを超えても行に入れる。
fn first_row_end(
    text: &str,
    max_width: f32,
    max_end: usize,
    char_width: &mut impl FnMut(char) -> f32,
) -> usize {
    let mut sum = 0.0;
    // 最後の空白の後のバイト位置
    let mut after_space = None;
    for (index, c) in text.char_indices() {
        sum += char_width(c);
        if index > 0 && (sum > max_width || index >= max_end) {
            return after_space.unwrap_or(index);
        }
        if c == ' ' {
            after_space = Some(index + c.len_utf8());
        }
    }
    text.len()
}

/// 文書を折り返した行と、計算したときの `pixels_per_point`。
#[derive(Default)]
struct WrappedText {
    /// まだ計算していなければ `None`。
    pixels_per_point: Option<f32>,
    rows: Vec<&'static str>,
}

impl WrappedText {
    /// `text` の行を、折り返しの幅で折り返したもの。 計算するのは、最初と `pixels_per_point` が変わったときだけ。
    /// 改行は LF でも CRLF でもよく、行に `\r` は残らない。
    fn rows(
        &mut self,
        text: &'static str,
        pixels_per_point: f32,
        mut char_width: impl FnMut(char) -> f32,
        mut row_width: impl FnMut(&str) -> f32,
    ) -> &[&'static str] {
        if self.pixels_per_point != Some(pixels_per_point) {
            self.pixels_per_point = Some(pixels_per_point);
            self.rows = text
                .lines()
                .flat_map(|line| wrap_line(line, WRAP_WIDTH, &mut char_width, &mut row_width))
                .collect();
        }
        &self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 組んだ行の幅が、1 文字の幅の和と同じ場合の `row_width`。
    fn sum_of(char_width: impl Fn(char) -> f32) -> impl Fn(&str) -> f32 {
        move |row| row.chars().map(&char_width).sum()
    }

    /// 組んだ行の幅が、どの文字も幅 10 とした和より 1 広い場合の `row_width`。 空の行は 0。
    fn one_wider_than_the_sum(row: &str) -> f32 {
        if row.is_empty() {
            0.0
        } else {
            row.chars().count() as f32 * 10.0 + 1.0
        }
    }

    /// どの文字も幅 10 として、幅 50 で折り返す。
    fn wrap_at_50(line: &str) -> Vec<&str> {
        wrap_line(line, 50.0, |_| 10.0, sum_of(|_| 10.0))
    }

    #[test]
    fn a_line_is_split_at_the_width() {
        let cases: [(&str, &[&str]); 6] = [
            ("abcde", &["abcde"]),
            ("abcdef", &["abcde", "f"]),
            ("ab cdef", &["ab ", "cdef"]),
            ("", &[""]),
            ("あいうえおか", &["あいうえお", "か"]),
            ("abcdefghijk", &["abcde", "fghij", "k"]),
        ];
        for (line, expected) in cases {
            assert_eq!(wrap_at_50(line), expected, "入力: {line:?}");
            assert_eq!(wrap_at_50(line).concat(), line, "入力: {line:?}");
        }
    }

    #[test]
    fn a_word_that_follows_a_space_is_still_split_when_it_does_not_fit() {
        // 空白は幅 5、`w` は幅 40、ほかは 10
        let width = |c| match c {
            ' ' => 5.0,
            'w' => 40.0,
            _ => 10.0,
        };
        assert_eq!(
            wrap_line(" abcw", 50.0, width, sum_of(width)),
            [" ", "abc", "w"]
        );
    }

    #[test]
    fn a_character_wider_than_the_width_gets_its_own_row() {
        assert_eq!(
            wrap_line("ab", 50.0, |_| 100.0, sum_of(|_| 100.0)),
            ["a", "b"]
        );
    }

    #[test]
    fn a_row_that_is_shaped_wider_than_its_characters_is_cut_shorter() {
        let rows = wrap_line("abcdefgh", 50.0, |_| 10.0, one_wider_than_the_sum);
        assert_eq!(rows, ["abcd", "efgh"]);
        assert_eq!(rows.concat(), "abcdefgh");
    }

    #[test]
    fn a_row_shaped_to_exactly_the_width_is_kept() {
        let rows = wrap_line("abcdefgh", 50.0, |_| 10.0, sum_of(|_| 10.0));
        assert_eq!(rows, ["abcde", "fgh"]);
        assert_eq!(rows.concat(), "abcdefgh");
    }

    #[test]
    fn a_shorter_cut_still_prefers_the_last_space() {
        let cases: [(&str, &[&str]); 2] =
            [("ab cdef", &["ab ", "cdef"]), ("ab cd", &["ab ", "cd"])];
        for (line, expected) in cases {
            let rows = wrap_line(line, 50.0, |_| 10.0, one_wider_than_the_sum);
            assert_eq!(rows, expected, "入力: {line:?}");
            assert_eq!(rows.concat(), line, "入力: {line:?}");
        }
    }

    #[test]
    fn a_single_character_is_a_row_even_when_it_is_shaped_too_wide() {
        let rows = wrap_line("ab", 50.0, |_| 10.0, |_| 100.0);
        assert_eq!(rows, ["a", "b"]);
        assert_eq!(rows.concat(), "ab");
    }

    #[test]
    fn each_recut_measures_a_shorter_row() {
        // 空白で終わる行だけが 0.5 超える。 超えた分だけ和の上限を下げても同じ行が切り出されるので、長さでも縮める
        let mut measured = Vec::new();
        let rows = wrap_line(
            "ab cdef",
            50.0,
            |_| 10.0,
            |row: &str| {
                measured.push(row.to_owned());
                if row.ends_with(' ') {
                    50.5
                } else {
                    row.len() as f32 * 10.0
                }
            },
        );
        assert_eq!(rows, ["ab", " cdef"]);
        assert_eq!(measured, ["ab ", "ab", " cdef"]);
    }

    #[test]
    fn crlf_and_lf_give_the_same_rows() {
        for text in ["abcdef\n\ngh\n", "abcdef\r\n\r\ngh\r\n"] {
            let mut wrapped = WrappedText::default();
            // 折り返しの幅 628 の中に、1 文字 125 で 5 文字入る
            let rows = wrapped.rows(text, 1.0, |_| 125.0, sum_of(|_| 125.0));
            assert_eq!(rows, ["abcde", "f", "", "gh"], "入力: {text:?}");
        }
    }

    #[test]
    fn the_document_is_wrapped_at_628_px() {
        // 4 文字でちょうど 628 は入る
        let mut wrapped = WrappedText::default();
        assert_eq!(
            wrapped.rows("abcde", 1.0, |_| 157.0, sum_of(|_| 157.0)),
            ["abcd", "e"]
        );
        // 6 文字で 630 は、本文の幅 640 には収まるが、折り返しの幅には入らない
        let mut wrapped = WrappedText::default();
        assert_eq!(
            wrapped.rows("abcdef", 1.0, |_| 105.0, sum_of(|_| 105.0)),
            ["abcde", "f"]
        );
    }

    #[test]
    fn the_rows_are_computed_again_only_when_pixels_per_point_changes() {
        let mut wrapped = WrappedText::default();
        let mut measured = 0;
        let mut shaped = 0;
        // (pixels_per_point, 1 文字の幅を測った回数, 組んだ行の幅を測った回数)。 1 行だけなので、計算のたびに 3 回と 1 回
        for (pixels_per_point, characters, rows) in [
            (1.0, 3, 1),
            (1.0, 3, 1),
            (2.0, 6, 2),
            (2.0, 6, 2),
            (1.0, 9, 3),
        ] {
            let width_of = sum_of(|_| 10.0);
            wrapped.rows(
                "abc",
                pixels_per_point,
                |_| {
                    measured += 1;
                    10.0
                },
                |row| {
                    shaped += 1;
                    width_of(row)
                },
            );
            assert_eq!(
                (measured, shaped),
                (characters, rows),
                "pixels_per_point: {pixels_per_point}"
            );
        }
    }
}
