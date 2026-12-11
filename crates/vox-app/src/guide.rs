//! 右ペインの「ガイド」。 4 段階 (① 基本補正、② もっと補正、③ MIX、④ 書き出し) の見出しと、開いている段階の手順。
//!
//! 常に 1 つの段階だけを開く。 Phase 1 で使える手順はないため、手順はすべて無効の表示 (番号と題だけ) にし、
//! 説明文・ボタン・スライダー・選択・結果の表示は置かない。 開いている段階は UI 状態で、保存しない。

use eframe::egui::{
    self, Align, Align2, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, UiBuilder, vec2,
};

use crate::panels::HANDLE_WIDTH;
use crate::theme;

/// 段階の見出しの行の高さ (px)。
const HEADING_HEIGHT: f32 = 32.0;
/// 手順の行の高さ (px)。
const STEP_HEIGHT: f32 = 28.0;
/// 手順の番号を囲む丸の半径 (px)。 線の太さは 1 px。
const NUMBER_CIRCLE_RADIUS: f32 = 9.0;
/// 手順の番号の文字の大きさ。
const NUMBER_FONT_SIZE: f32 = 11.0;
/// 行の左右の余白 (px)。 右ペインの境界をつかむ場所 (左端の `HANDLE_WIDTH`) の右に取る。
const SIDE_PADDING: f32 = 8.0;
/// 手順の丸と題の間 (px)。
const CIRCLE_TITLE_GAP: f32 = 8.0;

/// ガイドの段階。 起動時は ① を開く。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuideStage {
    #[default]
    Basic,
    More,
    Mix,
    Export,
}

impl GuideStage {
    /// 上から並べる順。
    pub const ALL: [GuideStage; 4] = [Self::Basic, Self::More, Self::Mix, Self::Export];

    /// 見出しの文字 (開閉の印を除く)。
    pub fn heading(self) -> &'static str {
        match self {
            Self::Basic => "① 基本補正",
            Self::More => "② もっと補正",
            Self::Mix => "③ MIX",
            Self::Export => "④ 書き出し",
        }
    }
}

/// ガイドの手順 1 つ。 `number` は段階の中の番号 (1 から)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuideStep {
    pub number: u8,
    pub title: &'static str,
}

const BASIC_STEPS: [GuideStep; 4] = [
    GuideStep {
        number: 1,
        title: "歌ってみたボーカルを読み込む",
    },
    GuideStep {
        number: 2,
        title: "カラオケ音源を読み込む",
    },
    GuideStep {
        number: 3,
        title: "ボーカルを自動補正",
    },
    GuideStep {
        number: 4,
        title: "気になるところを手で直す",
    },
];

const MORE_STEPS: [GuideStep; 2] = [
    GuideStep {
        number: 1,
        title: "オリジナル音源を読み込む",
    },
    GuideStep {
        number: 2,
        title: "オリジナル基準で補正",
    },
];

const MIX_STEPS: [GuideStep; 4] = [
    GuideStep {
        number: 1,
        title: "声の大きさをそろえる",
    },
    GuideStep {
        number: 2,
        title: "気になるところの音量を手で直す",
    },
    GuideStep {
        number: 3,
        title: "エフェクトをかける",
    },
    GuideStep {
        number: 4,
        title: "バランスと音圧を整える",
    },
];

const EXPORT_STEPS: [GuideStep; 1] = [GuideStep {
    number: 1,
    title: "MIX 音源を書き出す",
}];

/// `stage` の手順 (上から順)。
pub fn steps(stage: GuideStage) -> &'static [GuideStep] {
    match stage {
        GuideStage::Basic => &BASIC_STEPS,
        GuideStage::More => &MORE_STEPS,
        GuideStage::Mix => &MIX_STEPS,
        GuideStage::Export => &EXPORT_STEPS,
    }
}

/// `rect` にガイドを描く。 閉じている段階の見出しを押したら、その段階を `open` にする。
/// 右ペインの高さが足りないときは縦にスクロールする。 右ペインの境界をつかむ場所 (左端の `HANDLE_WIDTH`) には、
/// スクロールの領域も部品も置かない。
pub fn show(ui: &mut egui::Ui, rect: Rect, open: &mut GuideStage) {
    ui.painter().rect_filled(rect, 0.0, theme::PANEL_BACKGROUND);
    let scroll_rect = Rect::from_min_max(
        Pos2::new((rect.left() + HANDLE_WIDTH).min(rect.right()), rect.top()),
        rect.max,
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt("guide")
            .max_rect(scroll_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(scroll_rect.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt("guide_scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            // 行どうしに隙間を置かない (行の高さは 32 px と 28 px のまま並ぶ)
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for stage in GuideStage::ALL {
                let is_open = stage == *open;
                if show_heading(ui, stage, is_open) && !is_open {
                    *open = stage;
                }
                if is_open {
                    for step in steps(stage) {
                        show_step(ui, step);
                    }
                }
            }
        });
}

/// 段階の見出しの行を描く。 見出しのボタンを押したら `true`。 ② の行の右に `任意` を置く。
fn show_heading(ui: &mut egui::Ui, stage: GuideStage, is_open: bool) -> bool {
    let (row, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEADING_HEIGHT), Sense::hover());
    let mut row_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(row.shrink2(vec2(SIDE_PADDING, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let mark = if is_open { "▾" } else { "▸" };
    let color = if is_open {
        theme::TEXT
    } else {
        theme::WEAK_TEXT
    };
    let button =
        egui::Button::new(RichText::new(format!("{mark} {}", stage.heading())).color(color))
            .frame(false)
            .min_size(vec2(0.0, HEADING_HEIGHT));
    let clicked = row_ui.add(button).clicked();
    if stage == GuideStage::More {
        row_ui.add_space(SIDE_PADDING);
        row_ui
            .add(egui::Label::new(RichText::new("任意").color(theme::WEAK_TEXT)).selectable(false));
    }
    clicked
}

/// 手順の行を描く。 左に番号を丸で囲んで描き (描画だけ。 部品にしない)、右に題を無効のラベルで置く。
fn show_step(ui: &mut egui::Ui, step: &GuideStep) {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), STEP_HEIGHT), Sense::hover());
    let center = Pos2::new(
        row.left() + SIDE_PADDING + NUMBER_CIRCLE_RADIUS,
        row.center().y,
    );
    let painter = ui.painter();
    painter.circle_stroke(
        center,
        NUMBER_CIRCLE_RADIUS,
        Stroke::new(1.0, theme::WEAK_TEXT),
    );
    painter.text(
        center,
        Align2::CENTER_CENTER,
        step.number.to_string(),
        FontId::proportional(NUMBER_FONT_SIZE),
        theme::WEAK_TEXT,
    );
    let title_left = center.x + NUMBER_CIRCLE_RADIUS + CIRCLE_TITLE_GAP;
    let mut title_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                Pos2::new(title_left.min(row.right()), row.top()),
                row.right_bottom(),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    // 右ペインが狭いときは、右端で途中から欠けずに、省略記号で終える (読み上げの文言は全文)
    title_ui.add_enabled(
        false,
        egui::Label::new(step.title).selectable(false).truncate(),
    );
}
