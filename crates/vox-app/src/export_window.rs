//! 書き出しの設定画面 (モーダルでないウィンドウ)。 選んだ値を持って描くだけで、書き出しの判定と開始は
//! `app/export_flow.rs` が行う。 選んだ値はアプリを閉じるまで覚え、保存しない。 設定の説明は、画面に出さず
//! ホバーで出す。

use eframe::egui;
use vox_core::{
    ExportChannels, ExportFormat, ExportMatchRate, ExportSettings, RATE_CHOICES, RateChoice,
    Seconds,
};

use crate::availability::Availability;
use crate::export_messages::{khz_text, match_rate_label, range_label};
use crate::labeled_combo::{label_column_width, labeled_combo};
use crate::{menu_style, theme};

/// ウィンドウの題。
const TITLE: &str = "MIX 音源を書き出す";
/// 中身の幅 (px)。 「エラー」ウィンドウと同じ。
const CONTENT_WIDTH: f32 = 480.0;
/// 選択肢の一覧の欄の幅 (px)。
const COMBO_WIDTH: f32 = 280.0;
/// 勧め、知らせ、理由の欄の高さの上限 (px)。 超える分はスクロールする。
const NOTICES_MAX_HEIGHT: f32 = 140.0;
/// ボタンの行の上に足す間 (px)。 部品の間の 4 px と合わせて、24 px 空く。
const BUTTON_ROW_GAP: f32 = 20.0;
/// 行の名前 (上から順)。 名前の列の幅は、この中でいちばん広い名前に合わせる。
const RANGE_NAME: &str = "範囲";
const RATE_NAME: &str = "サンプルレート";
const DEPTH_NAME: &str = "ビット深度";
const CHANNELS_NAME: &str = "チャンネル";

/// 聴こえているオリジナルのトラックがあるときの知らせ。
const ORIGINAL_NOTICE: &str = "オリジナルは書き出されません";

const RATE_DESCRIPTION: &str =
    "1 秒間の音を、どれだけ細かく記録するかです。 投稿先に指定がなければ、そのままで大丈夫です";
const DEPTH_DESCRIPTION: &str = "音の大きさを、どれだけ細かく記録するかです。 迷ったら 24 bit のままにしてください。 16 bit は投稿先に指定されたとき、32 bit float はほかの音楽ソフトで続きを作るときに選びます";
const MONO_DESCRIPTION: &str = "左右を混ぜて 1 つにします";
const DITHER_DESCRIPTION: &str = "とても小さな雑音を混ぜて、小さな音が荒く聞こえるのを防ぎます。 必要のない所には混ぜません。 迷ったらそのままで大丈夫です";
/// 32 bit float でディザを選べない理由。
const DITHER_FLOAT_REASON: &str = "32 bit float では必要ありません";
/// 範囲の一覧の、選べない項目の理由。
const NO_SELECTION_IN_SONG: &str = "タイムラインで、曲の中の範囲を選ぶと使えます";
const NO_LOOP_IN_SONG: &str = "曲の中にループ範囲を決めると使えます";

/// 書き出す範囲の選択。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeChoice {
    Whole,
    Selection,
    Loop,
}

/// ビット深度の選択。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitDepth {
    Int16,
    Int24,
    Float32,
}

/// 画面で選んでいる値。 ディザのオンとオフは、16 bit と 24 bit で別々に持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportChoices {
    pub range: RangeChoice,
    pub rate: RateChoice,
    pub depth: BitDepth,
    pub channels: ExportChannels,
    pub dither_16: bool,
    pub dither_24: bool,
}

impl Default for ExportChoices {
    fn default() -> Self {
        Self {
            range: RangeChoice::Whole,
            rate: RateChoice::MatchCoverVocal,
            depth: BitDepth::Int24,
            channels: ExportChannels::Stereo,
            dither_16: true,
            dither_24: false,
        }
    }
}

impl ExportChoices {
    /// 書き出しの設定。 範囲は含まない。
    pub fn settings(&self) -> ExportSettings {
        ExportSettings {
            rate: self.rate,
            format: match self.depth {
                BitDepth::Int16 => ExportFormat::Int16 {
                    dither: self.dither_16,
                },
                BitDepth::Int24 => ExportFormat::Int24 {
                    dither: self.dither_24,
                },
                BitDepth::Float32 => ExportFormat::Float32,
            },
            channels: self.channels,
        }
    }
}

/// 画面が描くために読む値。 閉じている間は作らない。
pub struct ExportView {
    /// 選択範囲とループ範囲を、曲の終わりで切った秒。 ないとき (切ると空のときを含む) は `None`。
    pub selection: Option<(Seconds, Seconds)>,
    pub loop_range: Option<(Seconds, Seconds)>,
    /// 音源に合わせる項目のレート。 決まらなければ `None`。
    pub match_rate: Option<ExportMatchRate>,
    /// 解析の途中の勧めの文。
    pub analyzing: Vec<String>,
    /// 聴こえているオリジナルのトラックがあるか。
    pub original_audible: bool,
    /// 書き出せない理由の文。 あれば `書き出す…` を無効にする。
    pub refusal: Vec<String>,
    /// 偽なら、ウィンドウの全体を操作できない (モーダルの表示中と、閉じる途中)。
    pub enabled: bool,
}

/// ウィンドウの表示状態と、選んでいる値。
#[derive(Default)]
pub struct ExportWindow {
    pub choices: ExportChoices,
    open: bool,
}

/// ウィンドウの識別子。 前に出すときに、描くときと同じ層を指せるように固定する。
fn window_id() -> egui::Id {
    egui::Id::unique("export_window")
}

impl ExportWindow {
    /// 「MIX 音源を書き出す…」を選んだとき。 すでに開いていれば、前に出す (閉じていたウィンドウは、egui が前に出す)。
    pub fn open(&mut self, ctx: &egui::Context) {
        if self.open {
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, window_id()));
        }
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 選んだ範囲がなければ `Whole` に戻す。
    pub fn drop_missing_range(&mut self, selection: bool, loop_range: bool) {
        let exists = match self.choices.range {
            RangeChoice::Whole => true,
            RangeChoice::Selection => selection,
            RangeChoice::Loop => loop_range,
        };
        if !exists {
            self.choices.range = RangeChoice::Whole;
        }
    }

    /// ウィンドウを描く。 閉じていれば何もしない。 `書き出す…` が押されたら `true`。
    pub fn show(&mut self, ctx: &egui::Context, view: &ExportView) -> bool {
        if !self.open {
            return false;
        }
        let mut open = true;
        let mut pressed = Pressed::default();
        let before = self.choices;
        let window = egui::Window::new(TITLE)
            .id(window_id())
            .open(&mut open)
            .enabled(view.enabled)
            .collapsible(false)
            .resizable(false)
            // 指定しないと egui の既定の幅が残り、中身の右に余白ができる
            .default_width(CONTENT_WIDTH)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center());
        theme::show_window(window, ctx, |ui| {
            ui.set_width(CONTENT_WIDTH);
            pressed = self.show_rows(ui, view);
        });
        // 操作できなくなる前から開いていた選択肢の一覧は、別の層なので押せる。 押しても値を変えない
        if !view.enabled {
            self.choices = before;
        }
        if !open || pressed.close {
            self.close();
        }
        pressed.export
    }

    /// 中身を上から順に描く。
    fn show_rows(&mut self, ui: &mut egui::Ui, view: &ExportView) -> Pressed {
        let names = [RANGE_NAME, RATE_NAME, DEPTH_NAME, CHANNELS_NAME];
        let name_width = label_column_width(ui, &names);
        self.range_row(ui, view, name_width);
        self.rate_row(ui, view, name_width);
        self.depth_row(ui, name_width);
        self.channels_row(ui, view.enabled, name_width);
        self.dither_row(ui, view.enabled);
        notices(ui, view);
        // 文がないときも同じ間が空くように、欄の外で足す
        ui.add_space(BUTTON_ROW_GAP);
        ui.horizontal(|ui| Pressed {
            export: theme::primary_button(ui, "書き出す…", view.refusal.is_empty()).clicked(),
            close: ui.button("閉じる").clicked(),
        })
        .inner
    }

    fn range_row(&mut self, ui: &mut egui::Ui, view: &ExportView, name_width: f32) {
        let name = |choice| match choice {
            RangeChoice::Whole => "曲全体".to_string(),
            RangeChoice::Selection => range_label("選択範囲", view.selection),
            RangeChoice::Loop => range_label("ループ範囲", view.loop_range),
        };
        let combo = egui::ComboBox::from_id_salt("export_window_range")
            .width(COMBO_WIDTH)
            .selected_text(name(self.choices.range));
        labeled_combo(ui, RANGE_NAME, name_width, combo, |ui| {
            let selection =
                Availability::when(view.selection.is_some(), || Some(NO_SELECTION_IN_SONG));
            let loop_range =
                Availability::when(view.loop_range.is_some(), || Some(NO_LOOP_IN_SONG));
            for (choice, availability) in [
                (RangeChoice::Whole, Availability::ENABLED),
                (RangeChoice::Selection, selection),
                (RangeChoice::Loop, loop_range),
            ] {
                let selected = self.choices.range == choice;
                let response =
                    menu_style::list_item(ui, selected, availability.enabled(), &name(choice));
                if theme::hints(response, None, availability.reason()).clicked() {
                    self.choices.range = choice;
                }
            }
        });
    }

    fn rate_row(&mut self, ui: &mut egui::Ui, view: &ExportView, name_width: f32) {
        let name = |choice| match choice {
            RateChoice::MatchCoverVocal => match_rate_label(view.match_rate),
            RateChoice::Fixed(rate) => khz_text(rate),
        };
        let combo = egui::ComboBox::from_id_salt("export_window_rate")
            .width(COMBO_WIDTH)
            .selected_text(name(self.choices.rate));
        let response = labeled_combo(ui, RATE_NAME, name_width, combo, |ui| {
            let fixed = RATE_CHOICES.map(RateChoice::Fixed);
            for choice in std::iter::once(RateChoice::MatchCoverVocal).chain(fixed) {
                let selected = self.choices.rate == choice;
                if menu_style::list_item(ui, selected, true, &name(choice)).clicked() {
                    self.choices.rate = choice;
                }
            }
        });
        theme::hover_text(response, RATE_DESCRIPTION);
    }

    fn depth_row(&mut self, ui: &mut egui::Ui, name_width: f32) {
        let name = |depth| match depth {
            BitDepth::Int24 => "24 bit",
            BitDepth::Int16 => "16 bit",
            BitDepth::Float32 => "32 bit float",
        };
        let combo = egui::ComboBox::from_id_salt("export_window_depth")
            .width(COMBO_WIDTH)
            .selected_text(name(self.choices.depth));
        let response = labeled_combo(ui, DEPTH_NAME, name_width, combo, |ui| {
            for depth in [BitDepth::Int24, BitDepth::Int16, BitDepth::Float32] {
                let selected = self.choices.depth == depth;
                if menu_style::list_item(ui, selected, true, name(depth)).clicked() {
                    self.choices.depth = depth;
                }
            }
        });
        theme::hover_text(response, DEPTH_DESCRIPTION);
    }

    /// `モノラル` の説明は、一覧の項目と、`モノラル` を選んでいるときの行 (名前から欄まで。 間の空きを含む) に出す。
    /// `enabled` はウィンドウを操作できるか。 一覧は別の層で、ウィンドウが無効でも重ねられるので、項目の説明はここで
    /// 止める。
    fn channels_row(&mut self, ui: &mut egui::Ui, enabled: bool, name_width: f32) {
        let name = |channels| match channels {
            ExportChannels::Stereo => "ステレオ",
            ExportChannels::Mono => "モノラル",
        };
        let description = |channels| match channels {
            ExportChannels::Stereo => None,
            ExportChannels::Mono => Some(MONO_DESCRIPTION),
        };
        let combo = egui::ComboBox::from_id_salt("export_window_channels")
            .width(COMBO_WIDTH)
            .selected_text(name(self.choices.channels));
        let response = labeled_combo(ui, CHANNELS_NAME, name_width, combo, |ui| {
            for channels in [ExportChannels::Stereo, ExportChannels::Mono] {
                let selected = self.choices.channels == channels;
                let response = menu_style::list_item(ui, selected, true, name(channels));
                let hint = description(channels).filter(|_| enabled);
                if theme::hints(response, hint, None).clicked() {
                    self.choices.channels = channels;
                }
            }
        });
        theme::hints(response, description(self.choices.channels), None);
    }

    /// ディザのチェック。 32 bit float では、チェックを外した見た目で無効にし、覚えた値は変えない。 ホバーは、
    /// 16 bit と 24 bit では説明、32 bit float では理由。 `window_enabled` が `false` なら、理由も出さない。
    fn dither_row(&mut self, ui: &mut egui::Ui, window_enabled: bool) {
        let mut unused = false;
        let (dither, enabled, description, reason) = match self.choices.depth {
            BitDepth::Int16 => (
                &mut self.choices.dither_16,
                true,
                Some(DITHER_DESCRIPTION),
                None,
            ),
            BitDepth::Int24 => (
                &mut self.choices.dither_24,
                true,
                Some(DITHER_DESCRIPTION),
                None,
            ),
            BitDepth::Float32 => (
                &mut unused,
                false,
                None,
                window_enabled.then_some(DITHER_FLOAT_REASON),
            ),
        };
        let response = theme::checkbox(ui, dither, "小さな音のざらつきを抑える（ディザ）", enabled);
        theme::hints(response, description, reason);
    }
}

/// このフレームで押されたボタン。
#[derive(Default)]
struct Pressed {
    export: bool,
    close: bool,
}

/// 解析の途中の勧め、聴こえているオリジナルがあるときの知らせ、書き出せない理由 (上から順)。 多くてもボタンが画面の
/// 外に出ないように、高さを限ってスクロールする。
fn notices(ui: &mut egui::Ui, view: &ExportView) {
    let original = view.original_audible.then_some(ORIGINAL_NOTICE);
    let mut lines = view
        .analyzing
        .iter()
        .map(String::as_str)
        .chain(original)
        .chain(view.refusal.iter().map(String::as_str))
        .peekable();
    if lines.peek().is_none() {
        return;
    }
    egui::ScrollArea::vertical()
        .max_height(NOTICES_MAX_HEIGHT)
        .show(ui, |ui| {
            for line in lines {
                ui.label(line);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices(depth: BitDepth, dither_16: bool, dither_24: bool) -> ExportChoices {
        ExportChoices {
            depth,
            dither_16,
            dither_24,
            ..ExportChoices::default()
        }
    }

    #[test]
    fn the_default_settings_match_the_cover_vocal_in_24_bit_stereo_without_dither() {
        assert_eq!(
            ExportChoices::default().settings(),
            ExportSettings {
                rate: RateChoice::MatchCoverVocal,
                format: ExportFormat::Int24 { dither: false },
                channels: ExportChannels::Stereo,
            }
        );
    }

    #[test]
    fn each_integer_depth_uses_its_own_dither_and_float_has_none() {
        let cases = [
            (
                choices(BitDepth::Int16, true, false),
                ExportFormat::Int16 { dither: true },
            ),
            (
                choices(BitDepth::Int16, false, true),
                ExportFormat::Int16 { dither: false },
            ),
            (
                choices(BitDepth::Int24, false, true),
                ExportFormat::Int24 { dither: true },
            ),
            (
                choices(BitDepth::Int24, true, false),
                ExportFormat::Int24 { dither: false },
            ),
            (
                choices(BitDepth::Float32, true, true),
                ExportFormat::Float32,
            ),
        ];
        for (choices, format) in cases {
            assert_eq!(choices.settings().format, format, "{choices:?}");
        }
    }

    #[test]
    fn the_settings_carry_the_rate_and_the_channels() {
        let choices = ExportChoices {
            rate: RateChoice::Fixed(96000),
            channels: ExportChannels::Mono,
            ..ExportChoices::default()
        };
        let settings = choices.settings();
        assert_eq!(settings.rate, RateChoice::Fixed(96000));
        assert_eq!(settings.channels, ExportChannels::Mono);
    }
}
