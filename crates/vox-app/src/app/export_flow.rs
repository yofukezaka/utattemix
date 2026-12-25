//! 書き出しの流れ。 設定画面 (`export_window.rs`) に渡す値を作り、選んだ範囲がなくなったら曲全体に戻す。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use eframe::egui;
use vox_core::{Seconds, TrackId};

use super::VoxApp;
use super::project_flow::Env;
use crate::export_messages::{analyzing_message, refusal_messages};
use crate::export_window::{ExportView, ExportWindow, RangeChoice};

/// 書き出しの UI 状態。 ドキュメントにも履歴にも入れず、保存しない。
#[derive(Default)]
pub(super) struct ExportFlow {
    pub(super) window: ExportWindow,
}

impl VoxApp {
    /// 「ファイル」>「MIX 音源を書き出す…」。
    pub(super) fn open_export_window(&mut self, ctx: &egui::Context) {
        self.export.window.open(ctx);
    }

    /// 毎フレーム呼ぶ。 選んだ範囲がなくなっていれば曲全体に戻し (閉じている間も)、開いていれば設定画面を描く。
    pub(super) fn show_export_window(&mut self, env: Env<'_>, closing: bool) {
        let rate = self.export.window.choices.rate;
        let clip = |range| self.session.clip_export_range(rate, range);
        let selection = self
            .selection
            .time
            .and_then(|time| clip((time.start_sec, time.end_sec)));
        let loop_range = self.session.loop_range().and_then(clip);
        self.export
            .window
            .drop_missing_range(selection.is_some(), loop_range.is_some());
        if !self.export.window.is_open() {
            return;
        }
        let view = ExportView {
            selection,
            loop_range,
            match_rate: self.session.export_match_rate(),
            analyzing: self
                .session
                .analyzing_export_tracks()
                .into_iter()
                .map(|id| analyzing_message(&self.track_name(id)))
                .collect(),
            refusal: self
                .session
                .export_refusal(&self.export.window.choices.settings(), self.export_range())
                .map_or_else(Vec::new, |refusal| {
                    refusal_messages(&refusal, |id| self.track_name(id))
                }),
            enabled: !closing && !self.modal_open(),
        };
        // `書き出す…` を押した後の書き出しの開始は、まだ作っていない (#279)
        self.export.window.show(env.ctx, &view);
    }

    /// 選んでいる範囲を、曲の終わりで切る前の秒で返す。 曲全体は `None`。
    fn export_range(&self) -> Option<(Seconds, Seconds)> {
        match self.export.window.choices.range {
            RangeChoice::Whole => None,
            RangeChoice::Selection => self
                .selection
                .time
                .map(|time| (time.start_sec, time.end_sec)),
            RangeChoice::Loop => self.session.loop_range(),
        }
    }

    /// 最後に確定した版の、トラックの名前。
    fn track_name(&self, id: TrackId) -> String {
        self.session
            .committed_document()
            .tracks()
            .iter()
            .find(|track| track.id == id)
            .map(|track| track.name.clone())
            .unwrap_or_default()
    }
}
