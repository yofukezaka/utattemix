//! 書き出しの流れ。 設定画面 (`export_window.rs`) に渡す値を作り、選んだ範囲がなくなったら曲全体に戻し、
//! `書き出す…` が押されたら書き出し先を決めて始める。 終わった書き出しの結果の文と、`フォルダを開く` も扱う。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use std::path::PathBuf;

use eframe::egui;
use vox_core::{ExistingDest, PreparedExport, Seconds, StartExportError, TrackId};

use super::VoxApp;
use super::project_flow::Env;
use crate::export_messages::{
    analyzing_message, default_export_name, export_result_message, export_result_summary,
    open_folder_failed_message, refusal_messages, source_in_use_message, with_wav_extension,
};
use crate::export_window::{ExportView, ExportWindow, RangeChoice};

/// 書き出しの UI 状態。 ドキュメントにも履歴にも入れず、保存しない。
#[derive(Default)]
pub(super) struct ExportFlow {
    pub(super) window: ExportWindow,
    /// 上書きの確認を出している書き出し。
    pub(super) pending: Option<PendingExport>,
    /// 終わった書き出しの結果。 次の書き出しの開始と、ドキュメントの差し替えで消す。
    pub(super) result: Option<ExportResult>,
}

/// 終わった書き出し。
pub(super) struct ExportResult {
    pub(super) dest: PathBuf,
    /// 音が割れないように下げた量 (0.1 dB 単位)。 下げていなければ `None`。
    pub(super) attenuation_tenths_db: Option<u32>,
}

/// 内容と書き出し先を決めて、まだ始めていない書き出し。
pub(super) struct PendingExport {
    prepared: PreparedExport,
    pub(super) dest: PathBuf,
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
        if self.export.window.show(env.ctx, &view) {
            self.begin_export(env);
        }
    }

    /// `書き出す…` を押したとき。 押した時点の内容を決めてから、書き出し先を選ばせる。 閉じる途中とモーダルの間は
    /// ボタンが無効なので、呼ばれない。
    fn begin_export(&mut self, env: Env<'_>) {
        self.commit_work_in_progress();
        // 断る理由は、次の描画で設定画面に出る。 ただし、入力の確定で曲が短くなって、選んでいた範囲が曲の外に出たときは、
        // 次の描画で範囲が `曲全体` に戻り (`show_export_window`)、理由は出ない
        let Ok(prepared) = self
            .session
            .prepare_export(&self.export.window.choices.settings(), self.export_range())
        else {
            return;
        };
        let name = default_export_name(self.session.project_path());
        let picked = match env.frame {
            Some(frame) => self.dialog.pick_export_file_modal(frame, &name),
            None => self.dialog.pick_export_file(&name),
        };
        let Some(picked) = picked else {
            return;
        };
        let (dest, appended) = with_wav_extension(picked);
        let pending = PendingExport { prepared, dest };
        // 足した名前は、OS のダイアログが確かめていない。 あるかを調べられないときは、あるものとして確かめる
        if appended && pending.dest.try_exists().unwrap_or(true) {
            self.export.pending = Some(pending);
            self.sync_hold();
        } else {
            self.start_export(pending);
        }
    }

    /// 決めた内容を書き出し始める。 始まったら、設定画面を閉じ、前の書き出しの結果を消す。 足した名前のファイルの
    /// 有無は呼ぶ前に確かめているので、ジョブには調べさせない。
    pub(super) fn start_export(&mut self, pending: PendingExport) {
        let PendingExport { prepared, dest } = pending;
        match self
            .session
            .start_export(prepared, dest.clone(), ExistingDest::Overwrite)
        {
            Ok(_) => {
                self.export.window.close();
                self.export.result = None;
            }
            // 設定画面は開いたままにする
            Err(StartExportError::SourceInUse) => {
                self.errors.push(source_in_use_message(&dest));
            }
            // 設定画面に理由が出る
            Err(StartExportError::AlreadyRunning) => {}
        }
    }

    /// ④-1 の結果の文 (最後の句点なし)。 終わった書き出しがなければ `None`。
    pub(super) fn export_result_summary(&self) -> Option<String> {
        self.export
            .result
            .as_ref()
            .map(|result| export_result_summary(&result.dest, result.attenuation_tenths_db))
    }

    /// ステータス表示の結果の文。 終わった書き出しがなければ `None`。
    pub(super) fn export_result_text(&self) -> Option<String> {
        self.export
            .result
            .as_ref()
            .map(|result| export_result_message(&result.dest, result.attenuation_tenths_db))
    }

    /// ④-1 の `フォルダを開く`。 書き出したファイルのあるフォルダを開き、開けなければ「エラー」ウィンドウに出す。
    pub(super) fn open_export_folder(&mut self) {
        let Some(folder) = self
            .export
            .result
            .as_ref()
            .and_then(|result| result.dest.parent())
        else {
            return;
        };
        if !self.os_features.open_folder(folder) {
            self.errors.push(open_folder_failed_message(folder));
        }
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
