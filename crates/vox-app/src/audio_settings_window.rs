//! 「オーディオ設定」ウィンドウ。 出力デバイス、サンプルレート、バッファサイズを選ぶ。
//!
//! モーダルにはしない。 選んだ時点で反映するため、題の横の閉じるボタン (×) で閉じても設定は変わらない。
//! 選択肢の並び (見つからないデバイスや対応していない値を先頭に加える規則) は vox-core が決め、ここは並べて文言を付けるだけ。

use eframe::egui;
use vox_core::{Session, buffer_options, device_options, find_device, rate_options};

use crate::messages::{buffer_option_label, device_option_label, rate_option_label};
use crate::{menu_style, theme};

/// ウィンドウの題。
const TITLE: &str = "オーディオ設定";
/// 選択肢の表示幅 (px)。
const COMBO_WIDTH: f32 = 280.0;

/// ウィンドウの表示状態。 開いているかだけを持つ (設定の値はセッションが持つ)。
#[derive(Default)]
pub struct AudioSettingsWindow {
    open: bool,
}

impl AudioSettingsWindow {
    /// 「設定」>「オーディオ設定」を選んだとき。 閉じていれば開き、出力デバイスの一覧を取り直す。
    /// すでに開いているときは、ウィンドウを 2 つにしない (一覧も取り直さない)。
    pub fn open(&mut self, session: &mut Session) {
        if !self.open {
            self.open = true;
            session.refresh_output_devices();
        }
    }

    /// ウィンドウを描き、選んだ設定をセッションに伝える。 閉じていれば何もしない。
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
        // 開き直しと書き込みはワーカーで動く。 結果は次の描画の `poll` が受け取る (アプリが停止中も一定の間隔で描画を要求する)
        theme::show_window(window, ctx, |ui| show_choices(ui, session));
        self.open = open;
    }
}

/// 3 つの選択を描き、選んだ設定をセッションに伝える。
fn show_choices(ui: &mut egui::Ui, session: &mut Session) {
    let settings = session.audio_settings().clone();
    let devices = session.output_devices().to_vec();
    let device = find_device(&settings, &devices);
    let device_choices = device_options(&settings, &devices);
    let rate_choices = rate_options(&settings, device);
    let buffer_choices = buffer_options(&settings, device);

    egui::Grid::new("audio_settings_choices")
        .num_columns(1)
        .show(ui, |ui| {
            let selected = device_choices
                .iter()
                .find(|option| option.choice == settings.device)
                .map(device_option_label)
                .unwrap_or_default();
            let mut chosen = None;
            let combo = egui::ComboBox::from_label("出力デバイス")
                .selected_text(selected)
                .width(COMBO_WIDTH);
            menu_style::combo_box(combo).show_ui(ui, |ui| {
                for option in &device_choices {
                    let is_selected = option.choice == settings.device;
                    let label = device_option_label(option);
                    if menu_style::list_item(ui, is_selected, true, &label).clicked()
                        && !is_selected
                    {
                        chosen = Some(option.choice.clone());
                    }
                }
            });
            if let Some(choice) = chosen {
                session.set_output_device(choice);
            }
            ui.end_row();

            let selected = rate_choices
                .iter()
                .find(|option| option.choice == settings.rate)
                .map(rate_option_label)
                .unwrap_or_default();
            let mut chosen = None;
            let combo = egui::ComboBox::from_label("サンプルレート")
                .selected_text(selected)
                .width(COMBO_WIDTH);
            menu_style::combo_box(combo).show_ui(ui, |ui| {
                for option in &rate_choices {
                    let is_selected = option.choice == settings.rate;
                    let label = rate_option_label(option);
                    if menu_style::list_item(ui, is_selected, true, &label).clicked()
                        && !is_selected
                    {
                        chosen = Some(option.choice);
                    }
                }
            });
            if let Some(choice) = chosen {
                session.set_sample_rate(choice);
            }
            ui.end_row();

            let selected = buffer_choices
                .iter()
                .find(|option| option.choice == settings.buffer)
                .map(buffer_option_label)
                .unwrap_or_default();
            let mut chosen = None;
            let combo = egui::ComboBox::from_label("バッファサイズ")
                .selected_text(selected)
                .width(COMBO_WIDTH);
            menu_style::combo_box(combo).show_ui(ui, |ui| {
                for option in &buffer_choices {
                    let is_selected = option.choice == settings.buffer;
                    let label = buffer_option_label(option);
                    if menu_style::list_item(ui, is_selected, true, &label).clicked()
                        && !is_selected
                    {
                        chosen = Some(option.choice);
                    }
                }
            });
            if let Some(choice) = chosen {
                session.set_buffer_size(choice);
            }
            ui.end_row();
        });
}
