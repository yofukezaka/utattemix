//! 「キャッシュ設定」ウィンドウ。 キャッシュの使用量を見せ、上限 (GB) を入力欄で変える。
//!
//! 使用量の測定・掃除・上限の保存は vox-core の `Session` が行う。 ここは開閉と入力中の文字列を持ち、
//! 表示の文字列の組み立てと入力の解釈を、egui を持たない純粋な関数 (`format_cache_usage`、`parse_limit_input`) で行う。

use eframe::egui;
use vox_core::{
    BYTES_PER_GB, CACHE_LIMIT_MAX_GB, CACHE_LIMIT_MIN_GB, CacheUsage, Session, clamp_cache_limit_gb,
};

use crate::theme;

/// ウィンドウの題。
const TITLE: &str = "キャッシュ設定";

/// 入力欄の幅 (px)。
const FIELD_WIDTH: f32 = 80.0;
/// 先頭の 0 を除いた桁数がこの値以上なら、値を読まずに上限として扱う (`CACHE_LIMIT_MAX_GB` は 4 桁)。
const MAX_DIGITS: usize = 5;

/// ウィンドウの表示状態と、上限の入力中の文字列。 値 (上限と使用量) はセッションが持つ。
#[derive(Default)]
pub struct CacheSettingsWindow {
    open: bool,
    /// 入力欄にフォーカスがある間の文字列。 確定するか捨てるまで、セッションの上限は変えない。
    edit: Option<String>,
}

impl CacheSettingsWindow {
    /// 「設定」>「キャッシュ設定」を選んだとき。 閉じていれば開いて使用量の測定を始める。
    /// すでに開いているときは、ウィンドウを 2 つにしない (測り直さない)。
    pub fn open(&mut self, session: &mut Session) {
        if !self.open {
            self.open = true;
            self.edit = None;
            session.measure_cache_usage();
        }
    }

    /// ウィンドウを描き、確定した上限をセッションに伝える。 閉じていれば何もしない。
    pub fn show(&mut self, ctx: &egui::Context, session: &mut Session) {
        if !self.open {
            return;
        }
        let mut open = true;
        let window = egui::Window::new(TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center());
        // 測定と掃除はワーカーで動く。 結果は次の描画の `poll` が受け取る (アプリが停止中も一定の間隔で描画を要求する)
        theme::show_window(window, ctx, |ui| self.show_rows(ui, session));
        if !open {
            // 題の横の閉じるボタン (×) で閉じたフレーム。 入力中の文字列があれば確定する
            self.commit(session);
        }
        self.open = open;
    }

    /// 「使用量」と「上限」の 2 行を描く。 入力欄は、フォーカスを失ったとき (Enter、ほかをクリック) に確定し、
    /// Esc でフォーカスを失ったときは入力を捨てる。
    fn show_rows(&mut self, ui: &mut egui::Ui, session: &mut Session) {
        egui::Grid::new("cache_settings_rows")
            .num_columns(2)
            // 指定しないと部品の最小の高さになる。 「使用量」は文字だけの行
            .min_row_height(theme::TEXT_ROW_HEIGHT)
            .show(ui, |ui| {
                ui.label("使用量");
                ui.label(format_cache_usage(session.cache_usage()));
                ui.end_row();

                let label = ui.label("上限");
                ui.horizontal(|ui| {
                    let mut text = self
                        .edit
                        .clone()
                        .unwrap_or_else(|| session.cache_limit_gb().to_string());
                    let response = ui
                        .add(
                            theme::text_field(&mut text)
                                .id(egui::Id::unique("cache_settings_limit"))
                                .desired_width(FIELD_WIDTH),
                        )
                        .labelled_by(label.id);
                    if response.lost_focus() {
                        let escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
                        if escaped {
                            self.edit = None;
                        } else {
                            self.edit = Some(text);
                            self.commit(session);
                        }
                    } else if response.has_focus() {
                        self.edit = Some(text);
                    }
                    ui.label("GB");
                });
                ui.end_row();
            });
    }

    /// 入力中の文字列があれば、整数として読めるときだけ上限に確定する。 どちらの場合も入力を終え、
    /// 欄はセッションの上限を出す。
    fn commit(&mut self, session: &mut Session) {
        if let Some(text) = self.edit.take()
            && let Some(gb) = parse_limit_input(&text)
        {
            session.set_cache_limit_gb(gb);
        }
    }
}

/// 使用量の表示。 測定中は `計算中…`、測れなかったときは `測れませんでした`、測れたときは `<小数 1 桁> GB`。
pub fn format_cache_usage(usage: CacheUsage) -> String {
    match usage {
        CacheUsage::Measuring => "計算中…".to_string(),
        CacheUsage::Measured { bytes } => format_gigabytes(bytes),
        CacheUsage::Unavailable => "測れませんでした".to_string(),
    }
}

/// バイト数を GB (1024³ バイト) にして、小数点以下 1 桁に四捨五入した表示 (`<整数部>.<小数 1 桁> GB`)。
/// 浮動小数点数を通さず、整数で求める (ちょうど半分は大きい方)。
pub fn format_gigabytes(bytes: u64) -> String {
    let gigabyte = u128::from(BYTES_PER_GB);
    // 0.1 GB の単位の値 = バイト数 × 10 ÷ 1 GB の四捨五入 = (バイト数 × 20 + 1 GB) ÷ (2 × 1 GB) の切り捨て
    let tenths = (u128::from(bytes) * 20 + gigabyte) / (2 * gigabyte);
    format!("{}.{} GB", tenths / 10, tenths % 10)
}

/// 上限の入力の解釈。 整数ならその値を 1 から 1000 の範囲に収めて返し、整数でなければ `None`。
pub fn parse_limit_input(text: &str) -> Option<u32> {
    // `trim` は Unicode の空白 (全角の空白を含む) を除く
    let trimmed = text.trim();
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if negative {
        return Some(CACHE_LIMIT_MIN_GB);
    }
    // 桁が多い値は、`u32` に収まらないので読まずに上限にする
    let significant = digits.trim_start_matches('0');
    if significant.len() >= MAX_DIGITS {
        return Some(CACHE_LIMIT_MAX_GB);
    }
    let value = significant.parse::<u32>().unwrap_or(0);
    Some(clamp_cache_limit_gb(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u3_usage_is_shown_with_one_decimal_in_gigabytes() {
        // 0.25 GB ちょうどは大きい方 (0.3)、1 バイト少ないと 0.2
        assert_eq!(format_gigabytes(0), "0.0 GB");
        assert_eq!(format_gigabytes(268_435_456), "0.3 GB");
        assert_eq!(format_gigabytes(268_435_455), "0.2 GB");
        assert_eq!(format_gigabytes(1_073_741_824), "1.0 GB");
        // 10⁹ バイトは 0.93 GB
        assert_eq!(format_gigabytes(1_000_000_000), "0.9 GB");
        assert_eq!(format_gigabytes(10_737_418_240), "10.0 GB");
        // 桁区切りなし
        assert_eq!(format_gigabytes(1_181_116_006_400), "1100.0 GB");
        // 上限の大きさでも、掛け算であふれない
        assert_eq!(format_gigabytes(u64::MAX), "17179869184.0 GB");
    }

    #[test]
    fn u3_measured_usage_is_shown_in_gigabytes() {
        assert_eq!(
            format_cache_usage(CacheUsage::Measured {
                bytes: 1_073_741_824
            }),
            "1.0 GB"
        );
    }

    #[test]
    fn u3_measuring_and_unavailable_texts() {
        assert_eq!(format_cache_usage(CacheUsage::Measuring), "計算中…");
        assert_eq!(
            format_cache_usage(CacheUsage::Unavailable),
            "測れませんでした"
        );
    }

    #[test]
    fn parse_accepts_integers_and_clamps_them() {
        let cases: [(&str, u32); 10] = [
            ("1", 1),
            ("1000", 1000),
            ("0", 1),
            ("1001", 1000),
            ("-5", 1),
            ("-0", 1),
            (" 37 ", 37),
            ("0037", 37),
            ("99999999999999999999", 1000),
            ("4294967296", 1000),
        ];
        for (text, expected) in cases {
            assert_eq!(parse_limit_input(text), Some(expected), "入力: {text:?}");
        }
    }

    #[test]
    fn parse_trims_full_width_spaces() {
        assert_eq!(parse_limit_input("\u{3000}25\u{3000}"), Some(25));
    }

    #[test]
    fn parse_rejects_non_integers() {
        for text in [
            "", "   ", "1.5", "abc", "12a", "１２", "+5", "--5", "1 2", "-", "-a",
        ] {
            assert_eq!(parse_limit_input(text), None, "入力: {text:?}");
        }
    }
}
