//! ツールバー。 左から、履歴 (元に戻す・やり直す)、再生コントローラー (先頭へ・停止・再生 / 一時停止・ループ再生)、
//! 表示 (再生位置・小節・BPM・拍子・キー)、右端に比較の部品を並べる。
//!
//! ボタンはアイコンだけで、名前の文字は描かない。 名前は読み上げの名前とツールチップで出す (`named_button`)。
//! アイコンはフォントの記号に頼らず、図形で描く。 小節・BPM・拍子・キーと比較の部品は Phase 1 では値がないため、
//! 置き場所だけを作り、キーの選択と比較の部品は無効にする。 押されたボタンは `ToolbarCommand` として返し、
//! 実行はアプリが行う (この部品は `Session` に触れない)。

use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, Margin, Painter, Rect, Shape, Stroke, Ui, pos2,
    vec2,
};

use crate::named_button;
use crate::theme;

/// ボタンの大きさ (px)。
const BUTTON_WIDTH: f32 = 28.0;
const BUTTON_HEIGHT: f32 = 24.0;
/// 同じ区分のボタンの間 (px)。
const BUTTON_GAP: f32 = 4.0;
/// 区分の間 (px)。 ボタンの端どうしの間隔 (前後のボタンの間隔 2 つぶんを含む)。
const SECTION_GAP: f32 = 12.0;
/// 再生位置の表示の最小の幅 (px)。 数字が増減しても、後ろの部品が動かないようにする。
const POSITION_MIN_WIDTH: f32 = 64.0;
/// 表示の部品の枠の角丸 (px)。
const READOUT_CORNER_RADIUS: u8 = 4;
/// 小節・BPM・拍子・キーの、値がないときの表示。
const NO_VALUE: &str = "—";
const NO_BPM: &str = "— BPM";
/// 比較対象の選択肢。 先頭が選んでいる状態。 Phase 1 では選択を無効にする。
const COMPARE_TARGETS: [&str; 3] = ["比較なし", "補正前", "オリジナル"];
/// アイコンの線の太さ (px)。
const ICON_STROKE_WIDTH: f32 = 1.6;

/// ツールバーが描くために読む状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolbarState {
    pub can_undo: bool,
    pub can_redo: bool,
    pub playing: bool,
    pub looping: bool,
    /// 再生位置の表示 (`m:ss.mmm`)。
    pub position: String,
}

/// ツールバーで押されたボタン。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarCommand {
    Undo,
    Redo,
    ToStart,
    Stop,
    PlayPause,
    /// ループ再生を、指定した状態にする。
    SetLoop(bool),
}

/// ボタンのアイコン。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    Undo,
    Redo,
    ToStart,
    Stop,
    Play,
    Pause,
    Loop,
}

/// ツールバーの中身を描き、押されたボタンを返す。
pub fn show(ui: &mut Ui, state: &ToolbarState) -> Option<ToolbarCommand> {
    let mut command = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = BUTTON_GAP;
        // 履歴
        if icon_button(ui, "元に戻す", state.can_undo, false, Icon::Undo) {
            command = Some(ToolbarCommand::Undo);
        }
        if icon_button(ui, "やり直す", state.can_redo, false, Icon::Redo) {
            command = Some(ToolbarCommand::Redo);
        }
        ui.add_space(SECTION_GAP - 2.0 * BUTTON_GAP);

        // 再生コントローラー
        if icon_button(ui, "先頭へ", true, false, Icon::ToStart) {
            command = Some(ToolbarCommand::ToStart);
        }
        if icon_button(ui, "停止", true, false, Icon::Stop) {
            command = Some(ToolbarCommand::Stop);
        }
        let (name, icon) = if state.playing {
            ("一時停止", Icon::Pause)
        } else {
            ("再生", Icon::Play)
        };
        if icon_button(ui, name, true, false, icon) {
            command = Some(ToolbarCommand::PlayPause);
        }
        if icon_button(ui, "ループ再生", true, state.looping, Icon::Loop) {
            command = Some(ToolbarCommand::SetLoop(!state.looping));
        }
        ui.add_space(SECTION_GAP - 2.0 * BUTTON_GAP);

        // 表示
        readout(ui, &state.position, POSITION_MIN_WIDTH);
        readout(ui, NO_VALUE, 0.0);
        readout(ui, NO_BPM, 0.0);
        readout(ui, NO_VALUE, 0.0);
        ui.add_enabled_ui(false, |ui| {
            egui::ComboBox::from_id_salt("key_select")
                .selected_text(NO_VALUE)
                .width(40.0)
                .show_ui(ui, |ui| {
                    ui.label(NO_VALUE);
                })
                .response
                .accessible_name("キー");
        });

        // 右端: 比較の部品。 右から左へ置くため、チェック、選択、文字の順に加える
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(false, |ui| {
                let mut side_by_side = false;
                ui.checkbox(&mut side_by_side, "左右で比較");
                egui::ComboBox::from_id_salt("compare_target")
                    .selected_text(COMPARE_TARGETS[0])
                    .width(88.0)
                    .show_ui(ui, |ui| {
                        for target in COMPARE_TARGETS {
                            ui.label(target);
                        }
                    })
                    .response
                    .accessible_name("比較対象");
            });
            ui.label("比較して聴く");
        });
    });
    command
}

/// 名前が `name` のアイコンのボタンを 28 × 24 px で置き、押されたかを返す。 再生のボタン (再生・一時停止) は、
/// 背景を強調の色、アイコンを濃い色で描く。
fn icon_button(ui: &mut Ui, name: &str, enabled: bool, selected: bool, icon: Icon) -> bool {
    let (_, rect) = ui.allocate_space(vec2(BUTTON_WIDTH, BUTTON_HEIGHT));
    named_button::show(ui, rect, name, enabled, selected, |painter, rect, color| {
        if matches!(icon, Icon::Play | Icon::Pause) {
            painter.rect_filled(
                rect,
                CornerRadius::same(READOUT_CORNER_RADIUS),
                theme::ACCENT,
            );
            paint_icon(painter, rect, theme::WINDOW_BACKGROUND, icon);
        } else {
            paint_icon(painter, rect, color, icon);
        }
    })
    .clicked()
}

/// 枠線 (`theme::BORDER`、角丸 4) の中に文字だけを置く表示の部品。 `min_width` は文字の最小の幅 (0 なら指定なし)。
fn readout(ui: &mut Ui, text: &str, min_width: f32) {
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(READOUT_CORNER_RADIUS))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_min_width(min_width);
            ui.add(egui::Label::new(text).selectable(false));
        });
}

/// `rect` の中心に、色 `color` でアイコンを描く。 大きさは 12 px 角ほど。
fn paint_icon(painter: &Painter, rect: Rect, color: Color32, icon: Icon) {
    let center = rect.center();
    let stroke = Stroke::new(ICON_STROKE_WIDTH, color);
    // 中心からの相対の位置
    let at = |x: f32, y: f32| pos2(center.x + x, center.y + y);
    let fill = |points: Vec<egui::Pos2>| {
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    match icon {
        Icon::Undo => paint_turn_arrow(painter, center, stroke, 1.0),
        Icon::Redo => paint_turn_arrow(painter, center, stroke, -1.0),
        Icon::ToStart => {
            painter.line_segment([at(-5.0, -5.5), at(-5.0, 5.5)], stroke);
            fill(vec![at(5.5, -5.5), at(5.5, 5.5), at(-2.5, 0.0)]);
        }
        Icon::Stop => {
            painter.rect_filled(
                Rect::from_center_size(center, vec2(10.0, 10.0)),
                CornerRadius::same(1),
                color,
            );
        }
        Icon::Play => fill(vec![at(-4.0, -6.0), at(-4.0, 6.0), at(6.0, 0.0)]),
        Icon::Pause => {
            for left in [-5.0, 1.5] {
                painter.rect_filled(
                    Rect::from_min_max(at(left, -6.0), at(left + 3.5, 6.0)),
                    CornerRadius::ZERO,
                    color,
                );
            }
        }
        Icon::Loop => {
            // 上の矢印 (右向き) と、下の矢印 (左向き) で輪にする
            painter.add(Shape::line(
                vec![at(-6.0, 1.0), at(-6.0, -3.0), at(2.0, -3.0)],
                stroke,
            ));
            fill(vec![at(1.5, -6.5), at(6.5, -3.0), at(1.5, 0.5)]);
            painter.add(Shape::line(
                vec![at(6.0, -1.0), at(6.0, 3.0), at(-2.0, 3.0)],
                stroke,
            ));
            fill(vec![at(-1.5, 6.5), at(-6.5, 3.0), at(-1.5, -0.5)]);
        }
    }
}

/// 曲がった矢印。 `direction` が 1.0 なら左向きの矢じり (元に戻す)、-1.0 なら左右を反転して右向き (やり直す)。
fn paint_turn_arrow(painter: &Painter, center: egui::Pos2, stroke: Stroke, direction: f32) {
    let at = |x: f32, y: f32| pos2(center.x + direction * x, center.y + y);
    // 矢じりから右へ伸び、右側で下へ折り返して左へ戻る
    painter.add(Shape::line(
        vec![
            at(-3.0, -3.0),
            at(2.0, -3.0),
            at(4.5, -2.0),
            at(5.5, 0.5),
            at(4.5, 3.0),
            at(2.0, 4.0),
            at(-3.0, 4.0),
        ],
        stroke,
    ));
    painter.add(Shape::convex_polygon(
        vec![at(-6.5, -3.0), at(-2.5, -6.5), at(-2.5, 0.5)],
        stroke.color,
        Stroke::NONE,
    ));
}

/// 再生位置の表示 `m:ss.mmm`。 フレーム番号 ÷ 出力のサンプルレートの秒を、ミリ秒に四捨五入した整数から作る。
/// 計算は、フレーム番号 × 1000 を整数で求めてから出力のサンプルレートで割り、その商を四捨五入する
/// (小数部がちょうど 0.5 のときは 0 から遠い方)。 分は桁数を固定せず、秒は 2 桁、ミリ秒は 3 桁。
pub fn format_position(frames: u64, rate: u32) -> String {
    let rate = u128::from(rate.max(1));
    // 商の四捨五入 (割り切れない余りが分母の半分以上なら切り上げる。 ちょうど半分は 0 から遠い方)
    let millis = (u128::from(frames) * 1000 * 2 + rate) / (2 * rate);
    format!(
        "{}:{:02}.{:03}",
        millis / 60_000,
        millis / 1000 % 60,
        millis % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_position_is_zero_at_the_start() {
        assert_eq!(format_position(0, 48000), "0:00.000");
    }

    #[test]
    fn example_from_the_feature_doc() {
        // 出力 48000 Hz で 3132000 フレーム = 65.25 秒
        assert_eq!(format_position(3_132_000, 48000), "1:05.250");
    }

    #[test]
    fn u5_a_fraction_below_half_a_millisecond_rounds_down() {
        // 23 フレーム = 0.479… ミリ秒
        assert_eq!(format_position(23, 48000), "0:00.000");
    }

    #[test]
    fn u5_exactly_half_a_millisecond_rounds_away_from_zero() {
        // 24 フレーム = ちょうど 0.5 ミリ秒
        assert_eq!(format_position(24, 48000), "0:00.001");
    }

    #[test]
    fn u5_just_below_a_minute_boundary_keeps_the_minute() {
        // 2879975 フレーム = 59999.479… ミリ秒
        assert_eq!(format_position(2_879_975, 48000), "0:59.999");
    }

    #[test]
    fn u5_exactly_half_a_millisecond_before_a_minute_rounds_up_into_the_next_minute() {
        // 2879976 フレーム = ちょうど 59999.5 ミリ秒
        assert_eq!(format_position(2_879_976, 48000), "1:00.000");
    }

    #[test]
    fn the_minutes_have_no_fixed_width() {
        // 600 秒 = 10 分
        assert_eq!(format_position(600 * 44100, 44100), "10:00.000");
        // 6000 秒 = 100 分
        assert_eq!(format_position(6000 * 44100, 44100), "100:00.000");
    }

    #[test]
    fn the_seconds_have_two_digits_and_the_milliseconds_three() {
        // 5.007 秒
        assert_eq!(format_position(5007 * 8, 8000), "0:05.007");
    }

    #[test]
    fn a_very_large_frame_count_does_not_overflow() {
        // u64 の最大のフレーム番号でも、掛け算であふれない (384000 Hz の出力)
        assert_eq!(format_position(u64::MAX, 384_000), "800639933754:45.291");
    }
}
