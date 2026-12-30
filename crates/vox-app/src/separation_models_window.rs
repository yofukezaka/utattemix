//! 「ボーカル分離のモデル」ウィンドウ (f225)。 分離に使うモデルを、選び、ダウンロードし、消す。
//!
//! 選択、GPU の調べの結果、ダウンロード済みか、進み具合はセッションが持つ。 ここは開閉と、分離を待つ形だけを持つ。

use eframe::egui;
use vox_core::{ModelUsability, RemoveModelError, SeparationModel, Session, model_usability};

use crate::messages::{
    separation_model_hint, separation_model_no_gpu_reason, separation_model_remove_failed_message,
};
use crate::separation_support::UNSUPPORTED_WINDOWS;
use crate::theme;
use crate::widgets::{MARK_GAP, MARK_SIZE};

/// ウィンドウの題。
const TITLE: &str = "ボーカル分離のモデル";
/// 中身の幅 (px)。 蒸留版の `ダウンロード元` の行 (約 520 px に字下げ 24 px) を 1 行に収め、書体の差の余裕を持たせる。
const CONTENT_WIDTH: f32 = 560.0;
/// まとまりの間 (px)。
const GROUP_GAP: f32 = 12.0;
/// モデルの名前より下の行の字下げ (px)。 ラジオボタンの文字の左端にそろえる。
const DETAIL_INDENT: f32 = MARK_SIZE + MARK_GAP;

const DISCLAIMER: &str = "モデルのダウンロードと使用は自己責任でお願いします。 学習音源に利用制限のあるものが含まれるため、商用利用は各自で確認してください。";
const REMOVE_HINT: &str = "もう一度ダウンロードすると、また使えます";
const IN_USE_REASON: &str = "分離が終わると削除できます";
const SELECT_AFTER_PROBE_REASON: &str = "GPU を調べ終わると選べます";
const DOWNLOAD_AFTER_PROBE_REASON: &str = "GPU を調べ終わるとダウンロードできます";
const ALREADY_DOWNLOADED_REASON: &str = "ダウンロード済みです";

/// ウィンドウの表示状態。
#[derive(Default)]
pub struct SeparationModelsWindow {
    open: bool,
    /// 分離を待つ形で開いている。
    waiting: bool,
    /// 待つ形の終わり方。 `take_wait_outcome` で取り出すまで持つ。
    outcome: Option<ModelWaitOutcome>,
}

/// 分離を待つ形で開いたウィンドウの終わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelWaitOutcome {
    /// 今使うモデルがダウンロード済みになった。
    Ready,
    /// 使う人が閉じた。
    ClosedByUser,
}

impl SeparationModelsWindow {
    /// 「設定」>「ボーカル分離のモデル」を選んだとき。 開き、ファイルを見直し、GPU を調べる。 分離に対応しない
    /// Windows (`supported` が偽) では、GPU を調べない。
    pub fn open(&mut self, session: &mut Session, supported: bool) {
        self.open = true;
        session.refresh_separation_models();
        if supported {
            session.start_gpu_probe();
        }
    }

    /// 分離を待つ形で開く。 すでに開いていれば、待つ形に変える。
    #[cfg_attr(not(test), expect(dead_code, reason = "f226 (#468) が使う"))]
    pub fn open_for_separation(&mut self, session: &mut Session, supported: bool) {
        self.open(session, supported);
        self.waiting = true;
        self.outcome = None;
    }

    /// ウィンドウを描く。 `enabled` は終了の待ちでないか、`supported` は分離に対応する Windows か。 モデルを
    /// 消せなかったときは、「エラー」ウィンドウの文を返す。
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        session: &mut Session,
        enabled: bool,
        supported: bool,
    ) -> Option<String> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let mut message = None;
        let window = egui::Window::new(TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center());
        theme::show_window(window, ctx, |ui| {
            ui.set_width(CONTENT_WIDTH);
            if !enabled {
                ui.disable();
            }
            message = show_contents(ui, session, supported);
        });
        if !open {
            self.close(ModelWaitOutcome::ClosedByUser);
        } else if self.waiting && active_model_is_downloaded(session) {
            self.close(ModelWaitOutcome::Ready);
            // このフレームでは描いた後なので、次のフレームを描いて消す
            ctx.request_repaint();
        }
        message
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "f226 (#468) が使う"))]
    pub fn take_wait_outcome(&mut self) -> Option<ModelWaitOutcome> {
        self.outcome.take()
    }

    /// 閉じる。 待つ形だったときは、終わり方を覚える。
    fn close(&mut self, outcome: ModelWaitOutcome) {
        self.open = false;
        if std::mem::take(&mut self.waiting) {
            self.outcome = Some(outcome);
        }
    }
}

/// 今使うモデルがダウンロード済みか。 GPU を調べ終わるまでは、偽。
fn active_model_is_downloaded(session: &Session) -> bool {
    session
        .active_separation_model()
        .is_some_and(|active| session.separation_model_is_downloaded(active.model))
}

/// 中身を上から描く。 モデルを消せなかったときは、その文を返す。
fn show_contents(ui: &mut egui::Ui, session: &mut Session, supported: bool) -> Option<String> {
    ui.label(DISCLAIMER);
    let mut message = None;
    for model in session.separation_models() {
        add_group_gap(ui);
        message = show_model(ui, session, model, supported).or(message);
    }
    add_group_gap(ui);
    show_download(ui, session, supported);
    message
}

fn add_group_gap(ui: &mut egui::Ui) {
    // 前後の部品の間の分を引く
    ui.add_space(GROUP_GAP - ui.spacing().item_spacing.y);
}

/// 1 つのモデルのまとまり (ラジオボタン、作者などの行、ダウンロード済みなら `削除` の行) を描く。
fn show_model(
    ui: &mut egui::Ui,
    session: &mut Session,
    model: &'static SeparationModel,
    supported: bool,
) -> Option<String> {
    let reason = if !supported {
        Some(UNSUPPORTED_WINDOWS.to_string())
    } else {
        match model_usability(model, session.gpu_state()) {
            ModelUsability::Usable => None,
            ModelUsability::Probing => Some(SELECT_AFTER_PROBE_REASON.to_string()),
            ModelUsability::NoUsableGpu => Some(separation_model_no_gpu_reason(model.display_name)),
        }
    };
    let selected = session.shown_separation_model().id == model.id;
    let name = format!("{}（{}）", model.display_name, model.size_label);
    let radio = theme::radio(ui, selected, &name, reason.is_none());
    let hint = separation_model_hint(model);
    if theme::hints(radio, Some(&hint), reason.as_deref()).clicked() {
        session.select_separation_model(model);
    }

    ui.horizontal(|ui| {
        ui.add_space(DETAIL_INDENT);
        ui.vertical(|ui| {
            ui.label(format!("作者: {}", model.author));
            ui.label(format!("ライセンス: {}", model.license));
            ui.label(format!("ダウンロード元: {}", model.source));
            if session.separation_model_is_downloaded(model) {
                show_downloaded(ui, session, model)
            } else {
                None
            }
        })
        .inner
    })
    .inner
}

/// `ダウンロード済み` と `削除` の行。
fn show_downloaded(
    ui: &mut egui::Ui,
    session: &mut Session,
    model: &'static SeparationModel,
) -> Option<String> {
    let reason = session
        .separation_model_is_in_use(model)
        .then_some(IN_USE_REASON);
    ui.horizontal(|ui| {
        ui.label("ダウンロード済み");
        let button = ui.add_enabled(reason.is_none(), egui::Button::new("削除"));
        let pressed = theme::hints(button, Some(REMOVE_HINT), reason).clicked();
        (pressed && session.remove_separation_model(model) == Err(RemoveModelError::Failed))
            .then(|| separation_model_remove_failed_message(model.display_name))
    })
    .inner
}

/// いちばん下の行。 ダウンロードの間は進み具合と `キャンセル`、そうでなければ `ダウンロード`。
fn show_download(ui: &mut egui::Ui, session: &mut Session, supported: bool) {
    if let Some(download) = session.model_download() {
        ui.horizontal(|ui| {
            ui.label(format!("ダウンロードしています… {}%", download.percent));
            if ui.button("キャンセル").clicked() {
                session.cancel_job(download.job);
            }
        });
        return;
    }
    let model = session.shown_separation_model();
    let reason = if !supported {
        Some(UNSUPPORTED_WINDOWS)
    } else if model_usability(model, session.gpu_state()) == ModelUsability::Probing {
        Some(DOWNLOAD_AFTER_PROBE_REASON)
    } else if session.separation_model_is_downloaded(model) {
        Some(ALREADY_DOWNLOADED_REASON)
    } else {
        None
    };
    let button = theme::primary_button(ui, "ダウンロード", reason.is_none());
    if theme::hints(button, None, reason).clicked() {
        session.start_model_download(model);
    }
}
