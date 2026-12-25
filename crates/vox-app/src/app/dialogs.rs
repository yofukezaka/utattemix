//! ダイアログ。 エラーの表示、オーディオ設定、キャッシュ設定、テンポと拍子、ライセンス表記、書き出しの設定画面、確認・復旧の提案の
//! モーダル、音声ファイルの選択、再リンクのファイルの選択を、`draw` の最後でまとめて扱う。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use std::path::PathBuf;

use eframe::egui::Pos2;
use vox_core::TrackRole;

use super::VoxApp;
use super::project_flow::Env;
use crate::confirm_dialog::{self, MissingRecentChoice, OverwriteChoice, UnsavedChoice};
use crate::recovery_dialog::{self, RecoveryChoice};

impl VoxApp {
    /// 1 フレームの最後に、ダイアログを出す順に処理する。 エラー、オーディオ設定、キャッシュ設定、テンポと拍子、
    /// ライセンス表記、書き出しの設定画面、モーダル、音声ファイルの選択 (`pending_role` が選ばれていれば)、再リンクの順。 閉じる途中
    /// (`closing`) のフレームでは、新しいジョブを始めない。 `tempo_window_pos` は「テンポと拍子」を最初に開く位置。
    pub(super) fn show_dialogs(
        &mut self,
        env: Env<'_>,
        pending_role: Option<TrackRole>,
        closing: bool,
        tempo_window_pos: Pos2,
    ) {
        self.errors.show(env.ctx, self.proposal_open());
        self.audio_settings.show(env.ctx, &mut self.session);
        self.cache_settings.show(env.ctx, &mut self.session);
        // ウィンドウは別の層なので、終了の待ちの `ui.disable()` が効かない
        let enabled = !self.shutting_down();
        if let Some(command) =
            self.tempo_window
                .show(env.ctx, &mut self.session, tempo_window_pos, enabled)
        {
            self.commit_pending_input();
            self.session.apply(command);
        }
        self.license_window.show(env.ctx);
        self.show_export_window(env, closing);
        self.show_modals(env);

        // ファイル選択ダイアログ (メニューの項目を選んだフレームの最後に開く)。
        // 読み込みを始めてから、再描画の間隔を決める。 閉じる要求のフレームでは、新しいジョブを始めない
        if let Some(role) = pending_role.filter(|_| !closing) {
            let picked = match env.frame {
                Some(frame) => self.dialog.pick_audio_modal(frame),
                None => self.dialog.pick_audio(),
            };
            if let Some(path) = picked {
                self.session.start_load(role, path);
            }
        }
        if !closing {
            self.run_relink(env);
        }
    }

    /// 開いている確認のダイアログを描き、選ばれた操作を実行する。
    fn show_modals(&mut self, env: Env<'_>) {
        if let Some(operation) = self.flow.confirm.clone() {
            let Some(choice) = confirm_dialog::unsaved_changes(env.ctx) else {
                return;
            };
            self.flow.confirm = None;
            match choice {
                UnsavedChoice::Save => {
                    self.commit_pending_input();
                    match self.session.project_path().map(PathBuf::from) {
                        Some(dir) => {
                            self.start_save(dir, Some(operation));
                        }
                        None => self.save_to_chosen_folder(Some(operation), env),
                    }
                }
                UnsavedChoice::Discard => self.perform(operation, env),
                UnsavedChoice::Cancel => {}
            }
            self.sync_hold();
        } else if let Some(path) = self.flow.overwrite.clone() {
            let Some(choice) = confirm_dialog::overwrite(env.ctx, &path) else {
                return;
            };
            self.flow.overwrite = None;
            match (choice, self.flow.save.clone()) {
                (OverwriteChoice::Overwrite, Some(request)) => {
                    let base_dir = std::env::current_dir().unwrap_or_default();
                    // 保存を始めた時点の表示設定のまま、上書きの確認をつけて保存し直す
                    self.session
                        .save_project(request.dir, request.view, base_dir, true);
                }
                // 「キャンセル」は保存をやめる (元の操作もやめる)
                _ => self.flow.save = None,
            }
            self.sync_hold();
        } else if let Some(path) = self.flow.missing_recent.clone() {
            let Some(choice) = confirm_dialog::missing_recent_project(env.ctx, &path) else {
                return;
            };
            self.flow.missing_recent = None;
            if choice == MissingRecentChoice::Remove {
                self.session.remove_recent_project(&path);
            }
            self.sync_hold();
        } else if let Some(dest) = self
            .export
            .pending
            .as_ref()
            .map(|pending| pending.dest.clone())
        {
            let Some(choice) = confirm_dialog::overwrite_export(env.ctx, &dest) else {
                return;
            };
            // 「キャンセル」では、決めた内容をここで捨てて、設定画面に戻る
            if let Some(pending) = self.export.pending.take()
                && choice == OverwriteChoice::Overwrite
            {
                self.start_export(pending);
            }
            self.sync_hold();
        } else if !self.shutting_down()
            && let Some(leftover) = self.session.pending_leftover()
        {
            let offset = self.local_offset.offset_seconds();
            match recovery_dialog::show(env.ctx, &leftover, offset) {
                Some(RecoveryChoice::Recover) => {
                    self.session.recover(&leftover);
                }
                Some(RecoveryChoice::Discard) => self.session.discard_leftover(&leftover),
                None => {}
            }
        }
    }
}
