//! プロジェクトの保存・開く・新規・ウィンドウを閉じるの流れ。 未保存の変更の確認と、別のプロジェクトへの
//! 上書きの確認、ドキュメントを差し替えるときの UI 状態の初期化、表示設定の写し取りと反映を持つ。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use std::path::PathBuf;

use eframe::egui::{self, ViewportCommand};
use vox_core::{PanelVisibility, SessionEvent, SourceHash, ViewSettings};

use super::VoxApp;
use crate::confirm_dialog::{self, OverwriteChoice, UnsavedChoice};
use crate::messages::{
    open_failure_message, relink_hash_mismatch_message, relink_unreadable_message,
    save_error_message,
};
use crate::project_menu::FileAction;
use crate::status::ProjectStatus;

/// プロジェクトの名前を持たない (一度も保存していない) ときの名前。
const UNTITLED: &str = "無題";

/// 未保存の変更の確認のあとに続ける、元の操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operation {
    /// ウィンドウを閉じる。
    Close,
    /// 新規プロジェクト。
    New,
    /// プロジェクトを開く。
    Open,
}

/// 始めた保存の要求。 上書きの確認の後に同じ要求をもう一度出せるよう、保存先と、保存を始めた時点の表示設定を持つ。
#[derive(Debug, Clone)]
pub(super) struct SaveRequest {
    dir: PathBuf,
    view: ViewSettings,
    /// 保存が成功したら続ける元の操作 (未保存の変更の確認で「保存する」を選んだとき)。
    then: Option<Operation>,
}

/// プロジェクトの流れの UI 状態。 ドキュメントにも履歴にも入れない。
#[derive(Debug, Default)]
pub(super) struct Flow {
    /// 未保存の変更の確認を出している、元の操作。
    confirm: Option<Operation>,
    /// 上書きの確認を出している、保存先。
    overwrite: Option<PathBuf>,
    /// 実行中 (または上書きの確認の待ち) の保存の要求。
    save: Option<SaveRequest>,
    /// 保存の最中にウィンドウを閉じる操作があった (保存が終わってから進める)。
    close_waiting: bool,
    /// 閉じる操作を進めると決め、`Close` を送った (届き直す閉じる要求をそのまま受け入れる)。
    close_confirmed: bool,
    /// Ctrl+S が押された (メニューの「プロジェクトを保存」と同じに扱う)。
    pub(super) save_shortcut: bool,
    /// インスペクターの「再リンク」が押された、参照切れのソース。
    pub(super) relink: Option<SourceHash>,
}

/// 1 フレーム分の、ダイアログの親と描画の文脈。
#[derive(Clone, Copy)]
pub(super) struct Env<'a> {
    pub ctx: &'a egui::Context,
    pub frame: Option<&'a eframe::Frame>,
}

impl VoxApp {
    /// 確認のダイアログ (未保存の変更、上書き) を出しているか。 出している間は、メニュー、パネル、ショートカット、
    /// ウィンドウを閉じる操作を受け付けない。
    pub(super) fn modal_open(&self) -> bool {
        self.flow.confirm.is_some() || self.flow.overwrite.is_some()
    }

    /// ステータス表示に出す、プロジェクトの状態。
    pub(super) fn project_status(&self) -> ProjectStatus {
        let name_of = |path: &std::path::Path| {
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned()
        };
        ProjectStatus {
            name: self
                .session
                .project_path()
                .map_or_else(|| UNTITLED.to_string(), name_of),
            dirty: self.session.is_dirty(),
            saving: self.session.saving_path().map(name_of),
            history_lost: self.session.opened_without_history(),
        }
    }

    /// 今の表示設定 (拡大率・表示開始時刻・パネルの表示・各パネルの幅)。 保存を始める時点で写し取る。
    pub fn view_settings(&self) -> ViewSettings {
        ViewSettings {
            pixels_per_second: self.timeline.viewport.pixels_per_second,
            view_start: self.timeline.viewport.start_sec,
            panels: PanelVisibility {
                toolbar: self.toolbar_toggle.visible,
                track_list: self.track_list_toggle.visible,
                inspector: self.inspector_toggle.visible,
                transport: self.transport_toggle.visible,
                status: self.status_toggle.visible,
            },
            track_list_width: f64::from(self.track_list_width.width()),
            inspector_width: f64::from(self.inspector_width.width()),
        }
    }

    /// `view` (範囲の端に収めた後) を、画面に反映する。 表示開始時刻には、プロジェクトの長さと表示幅による制限をかける。
    fn apply_view(&mut self, view: ViewSettings) {
        let view = view.clamped();
        self.timeline.viewport.pixels_per_second = view.pixels_per_second;
        self.timeline.viewport.start_sec = view.view_start;
        let project_len = self.project_len_sec();
        self.timeline.viewport.clamp(project_len);
        self.toolbar_toggle.visible = view.panels.toolbar;
        self.track_list_toggle.visible = view.panels.track_list;
        self.inspector_toggle.visible = view.panels.inspector;
        self.transport_toggle.visible = view.panels.transport;
        self.status_toggle.visible = view.panels.status;
        self.track_list_width
            .set_width(view.track_list_width as f32);
        self.inspector_width.set_width(view.inspector_width as f32);
    }

    /// ドキュメントを差し替えたあとの UI 状態の初期化。 同じ `TrackId` が別のトラックを指しうるため、選択、範囲選択、
    /// インスペクターの未確定の入力とスライダーの操作、レーンのドラッグ、縦スクロールを引き継がない。
    fn reset_for_replacement(&mut self, ctx: &egui::Context, view: ViewSettings) {
        self.selected_track = None;
        self.inspector.discard_all();
        self.lane_drag = None;
        self.timeline.selection = None;
        self.timeline.cancel_press();
        self.timeline.vertical_scroll = 0.0;
        self.apply_view(view);
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
    }

    /// ウィンドウを閉じる要求を扱う。 閉じる操作をそのまま通すとき (未保存の変更も保存の最中もない、または確認を済ませて
    /// `Close` を送った後) に `true` を返す。 そうでなければ閉じる操作を取り消し、保存の最中なら終わるのを待ち、
    /// 未保存の変更があれば確認のダイアログを出す。
    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) -> bool {
        if !ctx.input(|input| input.viewport().close_requested()) {
            return false;
        }
        // 未確定の入力を確定し、トランザクションを commit する (未保存の変更かどうかは、その後に決める)
        self.commit_pending_input();
        self.finish_lane_drag();
        self.session.commit_transaction();
        self.inspector.release_all();
        if self.flow.close_confirmed {
            return true;
        }
        if self.modal_open() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return false;
        }
        if !self.session.is_saving() && !self.session.is_dirty() {
            return true;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if self.session.is_saving() {
            self.flow.close_waiting = true;
        } else {
            self.flow.confirm = Some(Operation::Close);
            self.sync_hold();
        }
        false
    }

    /// セッションの出来事のうち、プロジェクトの保存・開く・再リンクに関するものを扱う。
    pub(super) fn on_project_event(&mut self, event: SessionEvent, env: Env<'_>) {
        match event {
            SessionEvent::ProjectSaved { .. } => {
                if let Some(request) = self.flow.save.take()
                    && let Some(operation) = request.then
                {
                    self.perform(operation, env);
                }
            }
            SessionEvent::ProjectSaveFailed { path, error } => {
                self.errors.push(save_error_message(&path, &error));
                // 元の操作はやめる (アプリを終了せず、ドキュメントを変えない)
                self.flow.save = None;
            }
            SessionEvent::ProjectOverwriteConfirmNeeded { path } => {
                self.flow.overwrite = Some(path);
                self.sync_hold();
            }
            SessionEvent::ProjectOpened { view, .. } => self.reset_for_replacement(env.ctx, view),
            SessionEvent::ProjectOpenFailed { path, failure } => {
                self.errors.push(open_failure_message(&path, &failure));
            }
            SessionEvent::RelinkHashMismatch { .. } => {
                self.errors.push(relink_hash_mismatch_message());
            }
            SessionEvent::RelinkUnreadable { path, .. } => {
                self.errors.push(relink_unreadable_message(&path));
            }
            // 画面の状態は、フレームごとにセッションから読む
            SessionEvent::ProjectOpenedWithoutHistory | SessionEvent::RelinkCompleted { .. } => {}
            SessionEvent::TrackAdded(_)
            | SessionEvent::LoadFailed(_)
            | SessionEvent::NoOutputDevice
            | SessionEvent::OutputUnusable { .. } => {}
        }
    }

    /// 出来事を処理した後に、保存の終わりを待っていた閉じる操作を進める。
    pub(super) fn after_poll(&mut self, env: Env<'_>) {
        if self.flow.close_waiting && !self.session.is_saving() {
            self.flow.close_waiting = false;
            self.request_operation(Operation::Close, env);
        }
        self.sync_hold();
    }

    /// 開くジョブの差し替えを保留するか。 確認のダイアログの表示中と、閉じる操作を続けるための保存の最中は保留する。
    fn sync_hold(&mut self) {
        let hold = self.modal_open()
            || self
                .flow
                .save
                .as_ref()
                .is_some_and(|request| request.then == Some(Operation::Close));
        self.session.hold_replacement(hold);
    }

    /// 「ファイル」メニューのプロジェクトの項目を実行する。
    pub(super) fn run_file_action(&mut self, action: FileAction, env: Env<'_>) {
        match action {
            FileAction::Save => {
                if self.session.is_saving() {
                    return;
                }
                self.commit_pending_input();
                match self.session.project_path().map(PathBuf::from) {
                    Some(dir) => {
                        self.start_save(dir, None);
                    }
                    None => self.save_to_chosen_folder(None, env),
                }
            }
            FileAction::SaveAs => {
                if self.session.is_saving() {
                    return;
                }
                self.commit_pending_input();
                self.save_to_chosen_folder(None, env);
            }
            FileAction::New => {
                if !self.session.is_saving() && !self.session.is_opening() {
                    self.request_operation(Operation::New, env);
                }
            }
            FileAction::Open => {
                if !self.session.is_saving() && !self.session.is_opening() {
                    self.request_operation(Operation::Open, env);
                }
            }
        }
    }

    /// 元の操作を、未保存の変更がなければそのまま実行し、あれば確認のダイアログを出す。
    fn request_operation(&mut self, operation: Operation, env: Env<'_>) {
        if self.session.is_dirty() {
            self.flow.confirm = Some(operation);
            self.sync_hold();
        } else {
            self.perform(operation, env);
        }
    }

    /// 確認を済ませた元の操作を実行する。
    fn perform(&mut self, operation: Operation, env: Env<'_>) {
        match operation {
            Operation::Close => {
                // 保留した差し替えは適用せずに捨て、閉じる操作を進める
                self.session.discard_pending_replacement();
                self.flow.close_confirmed = true;
                env.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Operation::New => {
                if self.session.new_project() {
                    self.reset_for_replacement(env.ctx, ViewSettings::default());
                }
            }
            Operation::Open => {
                let picked = match env.frame {
                    Some(frame) => self.dialog.pick_project_folder_modal(frame),
                    None => self.dialog.pick_project_folder(),
                };
                if let Some(path) = picked {
                    self.session.open_project(path);
                }
            }
        }
    }

    /// 保存用のダイアログで保存先を決めて保存を始める。 キャンセルしたら何もしない (`then` の元の操作もやめる)。
    fn save_to_chosen_folder(&mut self, then: Option<Operation>, env: Env<'_>) {
        let picked = match env.frame {
            Some(frame) => self.dialog.pick_save_project_modal(frame),
            None => self.dialog.pick_save_project(),
        };
        if let Some(dir) = picked {
            self.start_save(dir, then);
        }
    }

    /// 今の表示設定を写し取って、保存を始める。 始められなければ (保存の最中) `false`。
    fn start_save(&mut self, dir: PathBuf, then: Option<Operation>) -> bool {
        let view = self.view_settings();
        let base_dir = std::env::current_dir().unwrap_or_default();
        let started = self
            .session
            .save_project(dir.clone(), view, base_dir, false);
        if started {
            self.flow.save = Some(SaveRequest { dir, view, then });
        }
        self.sync_hold();
        started
    }

    /// 開いている確認のダイアログを描き、選ばれた操作を実行する。
    pub(super) fn show_modals(&mut self, env: Env<'_>) {
        if let Some(operation) = self.flow.confirm {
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
        }
    }

    /// インスペクターの「再リンク」が押されていれば、ファイルを選ばせて再リンクのジョブを始める。
    pub(super) fn run_relink(&mut self, env: Env<'_>) {
        let Some(hash) = self.flow.relink.take() else {
            return;
        };
        let picked = match env.frame {
            Some(frame) => self.dialog.pick_audio_modal(frame),
            None => self.dialog.pick_audio(),
        };
        if let Some(path) = picked {
            self.session.start_relink(hash, path);
        }
    }
}
