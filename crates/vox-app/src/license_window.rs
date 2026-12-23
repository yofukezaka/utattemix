//! 「ライセンス表記」ウィンドウ。 実行ファイルに埋め込んだ `THIRD-PARTY-NOTICES.txt` (一覧の文書) をそのまま出す。
//!
//! 文書は長いので、本文の幅に合わせた折り返しは開いたときに 1 度だけ計算して持ち続け、見えている行だけを描く。
//! 折り返しは、egui を持たない純粋な関数 (`wrap_line`) で行う。

use eframe::egui::{self, emath::GuiRounding as _};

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
        egui::Window::new(TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .default_height(WINDOW_DEFAULT_HEIGHT)
            .show(ctx, |ui| self.show_body(ui));
        self.open = open;
    }

    /// 本文を描く。 どの行も同じ高さの 1 行で、見えている行だけを描く。
    fn show_body(&mut self, ui: &mut egui::Ui) {
        let font_id = egui::TextStyle::Body.resolve(ui.style());
        let pixels_per_point = ui.pixels_per_point();
        let text = self.text;
        let (rows, row_height) = ui.fonts_mut(|fonts| {
            let rows = self
                .wrapped
                .rows(text, pixels_per_point, |c| fonts.glyph_width(&font_id, c));
            // `show_rows` に渡す高さは、ラベルが実際に取る高さにそろえる。 書体の行の高さは、置くときに物理ピクセルと
            // 画面の座標の刻みに丸められ、そのまま渡すと、先頭から遠い行ほど位置がずれる
            let empty = fonts.layout_no_wrap(String::new(), font_id.clone(), egui::Color32::WHITE);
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

/// `line` を、幅の合計が `max_width` を超えない行に分ける。 `width` は 1 文字の幅。 行の中の最後の空白の後で切り、
/// 空白がなければ文字の間で切る。 分けた行をつなぐと `line` に戻る。 1 文字で `max_width` を超える文字は、
/// その文字だけで 1 行にする。
pub fn wrap_line(line: &str, max_width: f32, mut width: impl FnMut(char) -> f32) -> Vec<&str> {
    let mut rows = Vec::new();
    // 今の行の始めのバイト位置と、そこからの幅
    let mut start = 0;
    let mut row_width = 0.0;
    // 今の行の最後の空白の後のバイト位置と、そこまでの幅
    let mut after_space = None;
    for (index, c) in line.char_indices() {
        let char_width = width(c);
        // 空白の後で切った残りに `c` が入らないときは、続けて文字の間でも切る
        while row_width + char_width > max_width && index > start {
            let (end, used) = after_space.take().unwrap_or((index, row_width));
            rows.push(&line[start..end]);
            start = end;
            row_width -= used;
        }
        row_width += char_width;
        if c == ' ' {
            after_space = Some((index + c.len_utf8(), row_width));
        }
    }
    rows.push(&line[start..]);
    rows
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
        mut width: impl FnMut(char) -> f32,
    ) -> &[&'static str] {
        if self.pixels_per_point != Some(pixels_per_point) {
            self.pixels_per_point = Some(pixels_per_point);
            self.rows = text
                .lines()
                .flat_map(|line| wrap_line(line, WRAP_WIDTH, &mut width))
                .collect();
        }
        &self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// どの文字も幅 10 として、幅 50 で折り返す。
    fn wrap_at_50(line: &str) -> Vec<&str> {
        wrap_line(line, 50.0, |_| 10.0)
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
        assert_eq!(wrap_line(" abcw", 50.0, width), [" ", "abc", "w"]);
    }

    #[test]
    fn a_character_wider_than_the_width_gets_its_own_row() {
        assert_eq!(wrap_line("ab", 50.0, |_| 100.0), ["a", "b"]);
    }

    #[test]
    fn crlf_and_lf_give_the_same_rows() {
        for text in ["abcdef\n\ngh\n", "abcdef\r\n\r\ngh\r\n"] {
            let mut wrapped = WrappedText::default();
            // 折り返しの幅 628 の中に、1 文字 125 で 5 文字入る
            let rows = wrapped.rows(text, 1.0, |_| 125.0);
            assert_eq!(rows, ["abcde", "f", "", "gh"], "入力: {text:?}");
        }
    }

    #[test]
    fn the_document_is_wrapped_at_628_px() {
        // 4 文字でちょうど 628 は入る
        let mut wrapped = WrappedText::default();
        assert_eq!(wrapped.rows("abcde", 1.0, |_| 157.0), ["abcd", "e"]);
        // 6 文字で 630 は、本文の幅 640 には収まるが、折り返しの幅には入らない
        let mut wrapped = WrappedText::default();
        assert_eq!(wrapped.rows("abcdef", 1.0, |_| 105.0), ["abcde", "f"]);
    }

    #[test]
    fn the_rows_are_computed_again_only_when_pixels_per_point_changes() {
        let mut wrapped = WrappedText::default();
        let mut measured = 0;
        for (pixels_per_point, expected) in [(1.0, 3), (1.0, 3), (2.0, 6), (2.0, 6), (1.0, 9)] {
            wrapped.rows("abc", pixels_per_point, |_| {
                measured += 1;
                10.0
            });
            assert_eq!(measured, expected, "pixels_per_point: {pixels_per_point}");
        }
    }
}
