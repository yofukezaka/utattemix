//! ガイドの ②-1 の、原曲とのキーの差の行の状態と描画 (f231 の `### ②-1 の行`)。
//!
//! 行は `原曲とのキーの差`、`−`、数字、`＋`、右の部品 (`推定` か `自動に戻す`) を並べる。 幅に入らなければ、名前を上の行に
//! 置き、それでも入らなければ右の部品を次の行に置く。 折り返すかは、広いほうの `自動に戻す` の幅で決めるので、状態が
//! 替わっても `−` と `＋` の位置は動かない。

use eframe::egui::{self, Align2, Direction, Layout, RichText, TextStyle, vec2};

use vox_core::{EffectiveTranspose, Session, TrackRole, TransposeSemitones};

use crate::availability::Availability;
use crate::guide::{MANUAL_ITEM_GAP, add_small_sentence};
use crate::guide_original_step::ReferenceStep;
use crate::named_button;
use crate::theme;
use crate::toolbar::text_width;

const LABEL: &str = "原曲とのキーの差";
const LABEL_HINT: &str = "自分の歌がオリジナルの歌より何半音高いか（＋）、低いか（−）を表します";
/// 推定できないときの数字の欄の文字と、そのホバー。
const UNKNOWN: &str = "—";
const UNKNOWN_HINT: &str =
    "お手本か歌ってみたボーカルの音符が少ないため、推定できません。 − と ＋ で決められます";
/// `−` と `＋` の読み上げの名前とホバー。
const DOWN_NAME: &str = "半音下げる";
const UP_NAME: &str = "半音上げる";
const AT_MIN: &str = "−24 より下げられません";
const AT_MAX: &str = "＋24 より上げられません";
const ESTIMATED: &str = "推定";
const RESET: &str = "自動に戻す";
/// 自信がないときの文の前と後ろ。 迷う 2 つの値と割合は、あれば間に入る。
const LOW_CONFIDENCE_HEAD: &str = "キーの差をはっきり推定できませんでした";
const LOW_CONFIDENCE_TAIL: &str = "合わないときは − と ＋ で直してください";
/// `−` と `＋` の一辺 (px)。 ふつうのボタンの高さと同じ。
const BUTTON_SIZE: f32 = 32.0;
/// 数字の欄の幅 (px)。 どの値でも同じにして、ボタンの位置を動かさない。
const NUMBER_WIDTH: f32 = 40.0;

/// ②-1 のキーの差の行。 `Hidden` のほかは、上から当てはめて最初のもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDifferenceStep {
    /// 行を出さない。
    Hidden,
    /// 手で決めた値がある。
    Manual(i32),
    /// 推定した値がある。 `confident` は自信があるか。 `rival` は、迷う相手の (値, 割合 (%))。
    Estimated {
        semitones: i32,
        confident: bool,
        rival: Option<(i32, i32)>,
    },
    /// 推定できない。
    Unknown,
}

/// ②-1 のキーの差の行で押されたもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDifferencePress {
    /// `−`。
    Down,
    /// `＋`。
    Up,
    /// `自動に戻す`。
    Reset,
}

/// 行の状態を、最後に commit した版と、お手本の行の状態 `reference` から決める。 お手本の行が音符の数でないときと、解析済みの
/// 歌ってみたボーカルがないときは、行を出さない。
pub fn key_difference_step(session: &Session, reference: ReferenceStep) -> KeyDifferenceStep {
    if !matches!(reference, ReferenceStep::Analyzed { .. }) {
        return KeyDifferenceStep::Hidden;
    }
    let sung = session
        .committed_document()
        .tracks()
        .iter()
        .any(|track| track.role == TrackRole::CoverVocal && track.analysis.is_some());
    if !sung {
        return KeyDifferenceStep::Hidden;
    }
    match session.effective_transpose() {
        Some(EffectiveTranspose::Manual(semitones)) => KeyDifferenceStep::Manual(semitones.get()),
        Some(EffectiveTranspose::Estimated {
            semitones,
            confident,
            rival,
        }) => KeyDifferenceStep::Estimated {
            semitones: semitones.get(),
            confident,
            rival: rival.map(|rival| (rival.semitones.get(), rival.percent)),
        },
        None => KeyDifferenceStep::Unknown,
    }
}

/// 数字の右に置く部品。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Nothing,
    Estimated,
    Reset,
}

/// 行の並べ方。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrangement {
    /// すべて 1 行。
    OneLine,
    /// 名前の行と、残りの行。
    TwoLines,
    /// 名前の行、`−` と数字と `＋` の行、右の部品の行。
    ThreeLines,
}

/// `ui` (上から並べる) の幅に入る並べ方。 右の部品が何でも、`自動に戻す` のボタンの幅で決める。
fn arrangement(ui: &egui::Ui) -> Arrangement {
    let label = text_width(ui, LABEL, TextStyle::Body);
    let reset = text_width(ui, RESET, TextStyle::Button) + 2.0 * ui.spacing().button_padding.x;
    let controls = 2.0 * BUTTON_SIZE + NUMBER_WIDTH + 3.0 * MANUAL_ITEM_GAP + reset;
    let available = ui.available_width();
    if label + MANUAL_ITEM_GAP + controls <= available {
        Arrangement::OneLine
    } else if controls <= available {
        Arrangement::TwoLines
    } else {
        Arrangement::ThreeLines
    }
}

/// キーの差の行と、自信がないときの文を、`ui` (上から並べる) に描く。 `step` が `Hidden` なら何も置かない。 `enabled` が
/// `false` (閉じる処理の最中) なら、3 つのボタンは押せない。 押されたものを返す。
pub fn show_key_difference(
    ui: &mut egui::Ui,
    step: KeyDifferenceStep,
    enabled: bool,
) -> Option<KeyDifferencePress> {
    let (value, side) = match step {
        KeyDifferenceStep::Hidden => return None,
        KeyDifferenceStep::Manual(semitones) => (Some(semitones), Side::Reset),
        KeyDifferenceStep::Estimated { semitones, .. } => (Some(semitones), Side::Estimated),
        KeyDifferenceStep::Unknown => (None, Side::Nothing),
    };
    let mut press = None;
    match arrangement(ui) {
        Arrangement::OneLine => {
            ui.horizontal(|ui| {
                show_label(ui);
                show_controls(ui, value, enabled, &mut press);
                show_side(ui, side, enabled, &mut press);
            });
        }
        Arrangement::TwoLines => {
            show_label(ui);
            ui.horizontal(|ui| {
                show_controls(ui, value, enabled, &mut press);
                show_side(ui, side, enabled, &mut press);
            });
        }
        Arrangement::ThreeLines => {
            show_label(ui);
            ui.horizontal(|ui| show_controls(ui, value, enabled, &mut press));
            if side != Side::Nothing {
                // `推定` も高さ 32 px の行 (`horizontal`) に置き、`自動に戻す` に替わっても下の部品が動かないようにする
                ui.horizontal(|ui| show_side(ui, side, enabled, &mut press));
            }
        }
    }
    if let KeyDifferenceStep::Estimated {
        semitones,
        confident: false,
        rival,
    } = step
    {
        add_small_sentence(ui, &low_confidence_sentence(semitones, rival));
    }
    press
}

fn show_label(ui: &mut egui::Ui) {
    let text = RichText::new(LABEL).color(theme::TEXT);
    let label = ui.add(egui::Label::new(text).selectable(false));
    theme::hover_text(label, LABEL_HINT);
}

/// `−`、数字の欄、`＋` を並べる。 `value` が `None` なら、数字の欄は `—` で、起点は 0。
fn show_controls(
    ui: &mut egui::Ui,
    value: Option<i32>,
    enabled: bool,
    press: &mut Option<KeyDifferencePress>,
) {
    let start = value.unwrap_or(0);
    let down = Availability::when(start > TransposeSemitones::MIN, || Some(AT_MIN));
    if step_button(ui, DOWN_NAME, "−", down.and_quiet(enabled)) {
        *press = Some(KeyDifferencePress::Down);
    }
    let (text, hint) = match value {
        Some(semitones) => (semitones_text(semitones), LABEL_HINT),
        None => (UNKNOWN.to_string(), UNKNOWN_HINT),
    };
    let field = vec2(NUMBER_WIDTH, BUTTON_SIZE);
    let centered = Layout::centered_and_justified(Direction::LeftToRight);
    ui.allocate_ui_with_layout(field, centered, |ui| {
        let text = RichText::new(text).color(theme::TEXT);
        let number = ui.add(egui::Label::new(text).selectable(false));
        theme::hover_text(number, hint);
    });
    let up = Availability::when(start < TransposeSemitones::MAX, || Some(AT_MAX));
    if step_button(ui, UP_NAME, "＋", up.and_quiet(enabled)) {
        *press = Some(KeyDifferencePress::Up);
    }
}

/// 名前が `name` で、中央に `symbol` を描くボタン。 押されたら `true`。
fn step_button(ui: &mut egui::Ui, name: &str, symbol: &str, availability: Availability) -> bool {
    let (_, rect) = ui.allocate_space(vec2(BUTTON_SIZE, BUTTON_SIZE));
    let font = TextStyle::Button.resolve(ui.style());
    let response = named_button::show(
        ui,
        rect,
        name,
        name,
        availability,
        |painter, rect, color, _| {
            painter.text(rect.center(), Align2::CENTER_CENTER, symbol, font, color);
        },
    );
    response.clicked()
}

fn show_side(ui: &mut egui::Ui, side: Side, enabled: bool, press: &mut Option<KeyDifferencePress>) {
    match side {
        Side::Nothing => {}
        Side::Estimated => {
            add_small_sentence(ui, ESTIMATED);
        }
        Side::Reset => {
            if ui.add_enabled(enabled, egui::Button::new(RESET)).clicked() {
                *press = Some(KeyDifferencePress::Reset);
            }
        }
    }
}

/// 自信がないときの文。 迷う相手 `rival` (値と割合) があれば、推定値 `semitones`、相手の順に、値と割合を入れる。
fn low_confidence_sentence(semitones: i32, rival: Option<(i32, i32)>) -> String {
    let shares = rival.map_or_else(String::new, |(other, percent)| {
        format!(
            "（{}: {}%、{}: {percent}%）",
            semitones_text(semitones),
            100 - percent,
            semitones_text(other)
        )
    });
    format!("{LOW_CONFIDENCE_HEAD}{shares}。{LOW_CONFIDENCE_TAIL}")
}

/// 数字の書き方。 正は全角の `＋`、負は `−` (U+2212) を付ける。
pub fn semitones_text(semitones: i32) -> String {
    let sign = match semitones {
        0 => "",
        1.. => "＋",
        _ => "−",
    };
    format!("{sign}{}", semitones.unsigned_abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semitones_text_uses_the_minus_sign_and_the_full_width_plus() {
        for (semitones, expected) in [
            (-24, "\u{2212}24"),
            (-3, "\u{2212}3"),
            (0, "0"),
            (2, "\u{FF0B}2"),
            (24, "\u{FF0B}24"),
        ] {
            assert_eq!(semitones_text(semitones), expected, "{semitones}");
        }
    }
}
