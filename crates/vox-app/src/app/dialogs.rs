//! ダイアログ。 エラーの表示、オーディオ設定、キャッシュ設定、分離のモデル、テンポと拍子、使い方、ショートカット一覧、ライセンス表記、
//! バージョン情報、書き出しの設定画面、確認・復旧の提案のモーダル、音声ファイルの選択、再リンクのファイルの選択を、
//! `draw` の最後でまとめて扱う。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use std::path::PathBuf;

use eframe::egui::Pos2;
use vox_core::{ExistingDest, TrackRole, overwritable_note_count, overwritable_note_count_of};

use super::VoxApp;
use super::project_flow::{Env, Operation};
use crate::confirm_dialog::{
    self, ManualOverwriteChoice, ManualOverwriteCounts, ManualOverwriteTarget, MissingRecentChoice,
    OverwriteChoice, UnsavedChoice,
};
use crate::file_dialog::audio_title;
use crate::messages::{UNSAVED_CHANGES_QUESTION, switch_question};
use crate::recovery_dialog::{self, RecoveryChoice};

impl VoxApp {
    /// 1 フレームの最後に、ダイアログを出す順に処理する。 エラー、オーディオ設定、キャッシュ設定、分離のモデル、テンポと拍子、
    /// 使い方、ショートカット一覧、ライセンス表記、バージョン情報、書き出しの設定画面、モーダル、音声ファイルの選択
    /// (`pending_role` が選ばれていれば)、再リンクの順。 閉じる途中 (`closing`) のフレームでは、新しいジョブを始めない。
    /// `tempo_window_pos` は「テンポと拍子」を最初に開く位置。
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
        let supported = self.separation_supported();
        if let Some(message) =
            self.separation_models
                .show(env.ctx, &mut self.session, enabled, supported)
        {
            self.errors.push(message);
        }
        if let Some(command) =
            self.tempo_window
                .show(env.ctx, &mut self.session, tempo_window_pos, enabled)
        {
            self.commit_pending_input();
            self.session.apply(command);
        }
        self.usage_window.show(env.ctx);
        self.shortcut_window.show(env.ctx);
        self.license_window.show(env.ctx);
        self.version_window.show(env.ctx, self.os_features.as_ref());
        self.show_export_window(env, closing);
        self.show_modals(env);

        // ファイル選択ダイアログ (メニューの項目を選んだフレームの最後に開く)。
        // 読み込みを始めてから、再描画の間隔を決める。 閉じる要求のフレームでは、新しいジョブを始めない
        if let Some(role) = pending_role.filter(|_| !closing) {
            let title = audio_title(Some(role));
            let picked = match env.frame {
                Some(frame) => self.dialog.pick_audio_modal(frame, title),
                None => self.dialog.pick_audio(title),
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
            let question = if operation == Operation::Switch {
                switch_question(&self.session.opening_name().unwrap_or_default())
            } else {
                UNSAVED_CHANGES_QUESTION.to_string()
            };
            let Some(choice) = confirm_dialog::unsaved_changes(env.ctx, &question) else {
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
                UnsavedChoice::Discard => {
                    let opens = matches!(operation, Operation::Open | Operation::OpenRecent(_));
                    let state = self.session.edit_state();
                    self.perform(operation, env);
                    // 開くジョブが始まったら、「保存しない」を選んだ時点の状態を覚える (切り替えの確認の
                    // 「保存しない」は、`perform` が覚える)
                    if opens && self.session.is_opening() {
                        self.flow.discarded = Some(state);
                    }
                }
                // 切り替えの確認の「キャンセル」は、開くのをやめる
                UnsavedChoice::Cancel => {
                    if operation == Operation::Switch {
                        self.abandon_opening();
                    }
                }
            }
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
                _ => self.drop_save_request(),
            }
        } else if let Some(path) = self.flow.missing_recent.clone() {
            let Some(choice) = confirm_dialog::missing_recent_project(env.ctx, &path) else {
                return;
            };
            self.flow.missing_recent = None;
            if choice == MissingRecentChoice::Remove {
                self.session.remove_recent_project(&path);
            }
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
                self.start_export(pending, ExistingDest::Overwrite);
            }
        } else if let Some(target) = self.flow.manual_overwrite {
            self.show_manual_overwrite(target, env);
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

    /// 「手で直した音符も補正する…」の確認の画面を開く。 トランザクションの最中は何もしない。 入力中の欄を確定してから数え、
    /// `選んだ音符` の数が 1 以上ならそれを、そうでなければ `すべての音符` を選んでおく。
    pub(super) fn open_manual_overwrite(&mut self) {
        if self.session.in_transaction() {
            return;
        }
        self.commit_pending_input();
        let target = if self.manual_overwrite_counts().selected > 0 {
            ManualOverwriteTarget::SelectedNotes
        } else {
            ManualOverwriteTarget::AllNotes
        };
        self.flow.manual_overwrite = Some(target);
    }

    /// 上書きの対象ごとの数。 最後に commit した版で数える。 画面を開いている間は描画のたびに呼ぶので、解析の反映などで
    /// 版が変わると数も変わる。
    fn manual_overwrite_counts(&self) -> ManualOverwriteCounts {
        let document = self.session.committed_document();
        ManualOverwriteCounts {
            all: overwritable_note_count(document),
            selected: self.selected_notes_of_target().map_or(0, |(track, notes)| {
                overwritable_note_count_of(document, track, &notes)
            }),
        }
    }

    /// 上書きの確認の画面を描き、選ばれた操作を実行する。 `target` は選んでいる対象。 終了の途中になったら (保存の後に、
    /// 未保存の変更がなく終了が進んだときか、出し直した確認で「保存しない」を選んで終了が進んだとき。 終了はこの画面が
    /// 閉じるのを待たない)、何もせずに閉じる。
    fn show_manual_overwrite(&mut self, mut target: ManualOverwriteTarget, env: Env<'_>) {
        let choice = if self.shutting_down() {
            Some(ManualOverwriteChoice::Cancel)
        } else {
            let counts = self.manual_overwrite_counts();
            let off = self.all_strengths_off();
            confirm_dialog::manual_overwrite(env.ctx, &mut target, counts, off)
        };
        let Some(choice) = choice else {
            self.flow.manual_overwrite = Some(target);
            return;
        };
        self.flow.manual_overwrite = None;
        if choice == ManualOverwriteChoice::Overwrite {
            self.overwrite_manual_edits(target);
        }
    }
}
