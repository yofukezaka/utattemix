//! 「ショートカット一覧」ウィンドウ。 キーの一覧はショートカットの表 (`ShortcutTable::ROWS`) から作り、その下に
//! マウスの操作を固定の文で出す。

use eframe::egui;

use crate::help_frame::{self, HelpFrame};
use crate::shortcut_table::{ShortcutScope, ShortcutTable};
use crate::theme;

/// ウィンドウの題。
const TITLE: &str = "ショートカット一覧";
/// キーの表の、キーの列の幅 (px)。
const KEY_COLUMN_WIDTH: f32 = 124.0;
/// マウスの操作の表の、場所の列の幅 (px)。
const PLACE_COLUMN_WIDTH: f32 = 100.0;
/// マウスの操作の表の、操作の列の幅 (px)。
const OPERATION_COLUMN_WIDTH: f32 = 190.0;
/// 列の間 (px)。
const COLUMN_GAP: f32 = 12.0;
/// まとまり (どの画面でも、ボーカル編集で、マウスの操作) の間に足す余白 (px)。
const GROUP_GAP: f32 = 8.0;

/// マウスの操作の行 (場所, 操作, 説明)。 場所は、まとまりの最初の行だけに書く。
const MOUSE_ROWS: [(&str, &str, &str); 19] = [
    ("時間の目盛り", "クリック", "再生する位置を移す"),
    ("", "ドラッグ", "範囲を選ぶ"),
    ("", "ピンクの帯の端をドラッグ", "ループ範囲を直す"),
    ("タイムライン", "Ctrl+ホイール", "横に拡大・縮小する"),
    ("", "Shift+ホイール", "左右に動かす"),
    ("", "中ボタンのクリック", "再生する位置を移す"),
    ("", "波形を左右にドラッグ", "トラックの開始位置を動かす"),
    ("音符", "クリック", "音符を選ぶ"),
    ("", "Ctrl+クリック", "選ぶ音符を足す、外す"),
    (
        "",
        "Shift+クリック",
        "前に選んだ音符から、押した音符までを選ぶ",
    ),
    ("", "何もない所をドラッグ", "囲んだ音符を選ぶ"),
    ("", "上下にドラッグ", "音の高さを変える"),
    ("", "左右にドラッグ", "歌い始めの位置を変える"),
    ("", "右端を左右にドラッグ", "長さを変える"),
    (
        "",
        "Alt を押しながらドラッグ",
        "「半音に合わせる」「拍に合わせる」を逆にする",
    ),
    (
        "",
        "右クリック",
        "分ける、つなげる、無音にするなどのメニューを開く",
    ),
    (
        "スライダー",
        "Alt を押しながらドラッグ",
        "吸い付かせずに動かす",
    ),
    ("", "クリックした後に ← / →", "値を減らす、増やす"),
    (
        "ウィンドウ",
        "音声ファイルをドロップ",
        "歌ってみたボーカルとして読み込む",
    ),
];

/// ウィンドウの表示状態。
pub struct ShortcutWindow {
    frame: HelpFrame,
}

impl Default for ShortcutWindow {
    fn default() -> Self {
        Self {
            frame: HelpFrame::new(TITLE),
        }
    }
}

impl ShortcutWindow {
    /// 「ヘルプ」>「ショートカット一覧」を選んだとき。 すでに開いていれば、前に出す。
    pub fn open(&mut self, ctx: &egui::Context) {
        self.frame.open(ctx);
    }

    /// ウィンドウを描く。 閉じていれば何もしない。
    pub fn show(&mut self, ctx: &egui::Context) {
        self.frame.show_scrolling(ctx, show_contents);
    }
}

/// キーの一覧 (効く場面ごとに、表の順) と、マウスの操作を描く。
fn show_contents(ui: &mut egui::Ui) {
    for (scope, title) in [
        (ShortcutScope::Anywhere, "どの画面でも"),
        (ShortcutScope::VocalEditor, "ボーカル編集で"),
    ] {
        help_frame::heading(ui, title);
        for row in ShortcutTable::ROWS.iter().filter(|row| row.scope == scope) {
            let key = row.key_text();
            table_row(ui, &[(KEY_COLUMN_WIDTH, &key)], row.action.description());
        }
        ui.add_space(GROUP_GAP);
    }
    help_frame::heading(ui, "マウスの操作");
    for (place, operation, description) in MOUSE_ROWS {
        let cells = [
            (PLACE_COLUMN_WIDTH, place),
            (OPERATION_COLUMN_WIDTH, operation),
        ];
        table_row(ui, &cells, description);
    }
}

/// 表の 1 行。 `columns` は幅が固定の列 (幅, 文) で、`description` は残りの幅で折り返す。 文が空の列は、幅だけを取る。
fn table_row(ui: &mut egui::Ui, columns: &[(f32, &str)], description: &str) {
    theme::with_row_height(ui, theme::TEXT_ROW_HEIGHT, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            for &(width, text) in columns {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    if !text.is_empty() {
                        ui.label(text);
                    }
                });
            }
            ui.vertical(|ui| ui.label(description));
        });
    });
}
