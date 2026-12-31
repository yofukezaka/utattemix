//! プロジェクトの保存・開く・新規・ウィンドウを閉じるの流れ。 未保存の変更の確認と、別のプロジェクトへの
//! 上書きの確認、ドキュメントを差し替えるときの UI 状態の初期化、表示設定の写し取りと反映を持つ。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use std::path::PathBuf;

use eframe::egui::{self, ViewportCommand};
use vox_core::{
    EditState, ModelDownloadResult, PanelVisibility, ProjectOpenFailure, SessionEvent, SnapUnit,
    SourceHash, ViewSettings,
};

use super::VoxApp;
use super::export_flow::ExportResult;
use crate::confirm_dialog::ManualOverwriteTarget;
use crate::edit_tool::CancelKind;
use crate::file_dialog::audio_title;
use crate::messages::{
    analysis_failed_message, autosave_status_message, karaoke_analysis_failed_message,
    model_download_failure_message, open_failure_message, relink_hash_mismatch_message,
    relink_unreadable_message, save_error_message, separation_failed_message,
    separation_model_broken_message, separation_model_remove_failed_message,
    source_not_saved_message, vocal_alignment_failed_message,
};
use crate::project_menu::FileAction;
use crate::selection::NoteSelection;
use crate::status::ProjectStatus;
use crate::track_list::display_order;

/// プロジェクトの名前を持たない (一度も保存していない) ときの名前。
const UNTITLED: &str = "無題";

/// 未保存の変更の確認のあとに続ける、元の操作 (切り替えの確認では、開き終えた後の切り替え)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Operation {
    /// ウィンドウを閉じる。
    Close,
    /// 新規プロジェクト。
    New,
    /// プロジェクトを開く。
    Open,
    /// 「最近使ったプロジェクト」の一覧から選んだフォルダを開く (フォルダの選択を通さない)。
    OpenRecent(PathBuf),
    /// 開き終えたプロジェクトに切り替える (切り替えの確認)。
    Switch,
}

/// 始めた保存の要求。 上書きの確認の後に同じ要求をもう一度出せるよう、保存先と、保存を始めた時点の表示設定を持つ。
#[derive(Debug, Clone)]
pub(super) struct SaveRequest {
    pub(super) dir: PathBuf,
    pub(super) view: ViewSettings,
    /// 保存が成功したら続ける元の操作 (未保存の変更の確認か、切り替えの確認で「保存する」を選んだとき)。
    then: Option<Operation>,
}

/// 終了の進み具合 (2 段)。 閉じると決めた後に、ジョブのキャンセルと自動保存の 1 段目を済ませ、自動保存の書き込みが
/// 終わるのを描画しながら待ち (UI スレッドを止めない)、終わってから 2 段目でセッションのフォルダを消す。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shutdown {
    /// 閉じると決めていない。
    #[default]
    Idle,
    /// 1 段目を済ませ、自動保存の書き込みが終わるのを待っている。
    Waiting,
    /// 2 段目まで済ませた。 届く閉じる要求をそのまま受け入れる。
    Done,
}

/// プロジェクトの流れの UI 状態。 ドキュメントにも履歴にも入れない。
#[derive(Debug, Default)]
pub(super) struct Flow {
    /// 終了の進み具合。
    shutdown: Shutdown,
    /// このフレームは閉じる途中 (閉じる操作を通した、または自動保存の書き込みを待っている)。 新しいジョブを始めない。
    pub(super) closing: bool,
    /// 未保存の変更の確認か、切り替えの確認を出している、元の操作。
    pub(super) confirm: Option<Operation>,
    /// 上書きの確認を出している、保存先。
    pub(super) overwrite: Option<PathBuf>,
    /// 保存に成功し、進むのを待っている元の操作 (`continue_after_save` が進める)。 新規・開く・切り替えは、
    /// 書き出し先の上書きの確認と「手で直した音符も補正する…」の画面が閉じるまで残る。 その保存でプロジェクトに
    /// 写せない中に置く音源があると、空に戻して操作をやめる。
    after_save: Option<Operation>,
    /// 実行中 (または上書きの確認の待ち) の保存の要求。
    pub(super) save: Option<SaveRequest>,
    /// 「保存しない」を選んだ時点の編集の状態 (開く前の確認で選んで開くジョブが始まったときと、切り替えの確認で
    /// 選んだとき)。 切り替えるときもこの状態なら、未保存の変更があっても聞かない。 保存に成功したときと、開いている
    /// 途中でなくなったときに忘れる。
    pub(super) discarded: Option<EditState>,
    /// 一覧から開き始めたフォルダ。 開くジョブが「フォルダが見つからない」で終わり、そのフォルダがこれと同じときだけ、
    /// 一覧から消すかの確認を出す (「開く…」で選んだフォルダでは出さない)。
    recent_open: Option<PathBuf>,
    /// 見つからないときの確認 (一覧から消すか) を出している、フォルダ。
    pub(super) missing_recent: Option<PathBuf>,
    /// 手で直した値の上書きの確認を出している間の、選んでいる対象。
    pub(super) manual_overwrite: Option<ManualOverwriteTarget>,
    /// 保存の最中か、保存に続く操作が残っている間に、閉じる操作があった。 `continue_after_save` が続きの操作を
    /// 終了に替える。 保存の失敗と取りやめでも残る。 保存でプロジェクトに写せない中に置く音源があると、空に戻す。
    close_waiting: bool,
    /// 閉じる操作を進めると決め、`Close` を送った (届き直す閉じる要求をそのまま受け入れる)。
    close_confirmed: bool,
    /// Ctrl+S が押された (メニューの「保存」と同じに扱う)。
    pub(super) save_shortcut: bool,
    /// メニューの「終了」が選ばれた。 次の `handle_close_request` が、ウィンドウの閉じる要求と同じに扱う
    /// (そこで下ろす。 確認のダイアログで「キャンセル」を選んだときも、下りたまま)。
    pub(super) quit_requested: bool,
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
    /// 確認のダイアログ (未保存の変更、切り替え、上書き、一覧のプロジェクトが見つからない、書き出し先の上書き、
    /// 手で直した値の上書き) を出しているか。
    /// 出している間は、メニュー、パネル、ショートカット、ウィンドウを閉じる操作を受け付けない。
    fn confirm_open(&self) -> bool {
        self.flow.confirm.is_some()
            || self.flow.overwrite.is_some()
            || self.flow.missing_recent.is_some()
            || self.export.pending.is_some()
            || self.flow.manual_overwrite.is_some()
    }

    /// 復旧の提案のダイアログを出しているか。 確認のダイアログが出ている間は、提案を後に回す。
    pub(super) fn proposal_open(&self) -> bool {
        !self.confirm_open() && self.session.pending_leftover().is_some()
    }

    /// モーダルのダイアログ (確認、復旧の提案) を出しているか、終了の待ちの最中か。 その間は、メニュー、パネル、
    /// ショートカットを受け付けない。 ウィンドウを閉じる操作は、確認のダイアログの間だけ受け付けない (提案は決めないまま閉じられる)。
    pub(super) fn modal_open(&self) -> bool {
        self.confirm_open() || self.proposal_open() || self.shutting_down()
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
            autosave: autosave_status_message(&self.session.autosave_status()),
        }
    }

    /// 今の表示設定 (拡大率・表示開始時刻・パネルの表示・各パネルの幅)。 保存を始める時点で写し取る。
    pub fn view_settings(&self) -> ViewSettings {
        ViewSettings {
            pixels_per_second: self.timeline.viewport.pixels_per_second,
            view_start: self.timeline.viewport.start_sec,
            panels: PanelVisibility {
                // ツールバーは常に表示する。 保存形式 (版 1) の値は、常に true を書く
                toolbar: true,
                track_list: self.track_list_toggle.visible,
                // 保存形式は変えない。 `inspector` の値を右ペインの表示に使う (幅も `inspector_width`)
                inspector: self.side_pane_toggle.visible,
                transport: true,
                // ステータス表示も常に表示する。 保存形式 (版 1) の値は、常に true を書く
                status: true,
            },
            track_list_width: f64::from(self.track_list_width.width()),
            inspector_width: f64::from(self.side_pane_width.width()),
        }
    }

    /// `view` (範囲の端に収めた後) を、画面に反映する。 表示開始時刻には、プロジェクトの長さと表示幅による制限をかける。
    /// 2 つのペインの幅は反映しない (幅はプロジェクトに書くが、開くときは画面の幅を保つ)。
    fn apply_view(&mut self, view: ViewSettings) {
        let view = view.clamped();
        self.timeline.viewport.pixels_per_second = view.pixels_per_second;
        self.timeline.viewport.start_sec = view.view_start;
        let project_len = self.project_len_sec();
        self.timeline.viewport.clamp(project_len);
        // ツールバー・トランスポート・ステータス表示の値は、どれも読まない (常に表示する)
        self.track_list_toggle.visible = view.panels.track_list;
        self.side_pane_toggle.visible = view.panels.inspector;
    }

    /// ドキュメントを差し替えたあとの UI 状態の初期化。 同じ `TrackId` が別のトラックを指しうるため、選択、範囲選択、
    /// インスペクターの未確定の入力、押している操作 (スライダー、レーン、パネルの境界など)、縦スクロールを引き継がない。
    fn reset_for_replacement(&mut self, ctx: &egui::Context, view: ViewSettings) {
        // ドロップの待ち行列の残りは、差し替える前のドキュメントのもの (差し替えで読み込みのジョブはキャンセルされる)
        self.drop_queue.clear();
        self.separation_wait = None;
        self.selection.track = None;
        self.inspector.discard_edit();
        self.tempo_window.close_and_discard();
        self.selection.time = None;
        // 同じ識別子の音符が差し替えの後にもありうるため、選んでいる音符は版の比べに任せず空にする
        self.selection.notes = NoteSelection::default();
        self.note_selection_document = None;
        // 補正の結果の文は、差し替える前のドキュメントのもの。 強さと補正率は UI の設定として引き継ぐ
        self.correction_result = None;
        // 書き出しの結果も消す (差し替えた後に終わった書き出しの結果は、また出る)
        self.export.result = None;
        // 上書きの確認の対象は、差し替える前のドキュメントの音符。 新しいドキュメントには何もせずに閉じる。
        // 差し替えは画面が閉じるまで起きないので、ふつうは通らない (保険として残す)
        self.flow.manual_overwrite = None;
        // 押している操作は、切り替える前に確定している (`advance_switch`)。 切り替えの確認の表示中も残った分は、確定せずに
        // 終える。 パネルの境界のドラッグは、その時点の幅のまま終わる
        self.cancel_tools(CancelKind::Discard);
        self.timeline.lane_axis.vertical_scroll = 0.0;
        // 同じ TrackId が別のトラックを指しうるため、縮小の状態と行の高さも引き継がない
        self.timeline.reset_lanes();
        // 同じ TrackId が別のトラックを指しうるため、描いたレーンの順、一覧の音量スライダー、枠の対象のスライダーは、
        // 描き直すまで引かない
        self.layout.lane_tracks.clear();
        self.layout.track_volume_sliders.clear();
        self.layout.sliders.clear();
        // 差し替えたプロジェクトで最初に表示されるボーカルに、ボーカル編集の縦の表示位置を合わせ直す (拡大率とカーブの
        // 表示は変えない)
        self.vocal_editor.request_recenter();
        self.apply_view(view);
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
    }

    /// ウィンドウを閉じる要求を扱う。 閉じる操作をそのまま通すとき (未保存の変更も保存の最中も保存に続く操作もない、
    /// または確認を済ませて終了を進めた後) に `true` を返す。 そうでなければ閉じる操作を取り消し、保存の最中か
    /// 保存に続く操作が残っていれば終了を続きの操作にし (`continue_after_save` が進める)、そうでなくて未保存の
    /// 変更があれば確認のダイアログを出す。 閉じると決めたときは、ジョブをキャンセルして終わるのを待ち、
    /// 自動保存の書き込みが終わるまで閉じる操作を取り消して描画を続ける (`advance_shutdown`)。
    ///
    /// メニューの「終了」(`quit_requested`) も、閉じる要求と同じに扱う。 そのまま閉じてよいときは、閉じる要求が
    /// 届いていないため、閉じる操作 (`ViewportCommand::Close`) を自分で送る (届いた閉じる要求は、次のフレームで受け入れる)。
    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) -> bool {
        let quit = std::mem::take(&mut self.flow.quit_requested);
        if !quit && !ctx.input(|input| input.viewport().close_requested()) {
            return false;
        }
        let passing = self.process_close_request(ctx);
        if quit && passing {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        passing
    }

    /// 閉じる要求 (または「終了」) を扱う本体。 `handle_close_request` を参照。
    fn process_close_request(&mut self, ctx: &egui::Context) -> bool {
        // 入力とドラッグの途中を確定する (未保存の変更かどうかは、その後に決める)
        self.commit_work_in_progress();
        match self.flow.shutdown {
            Shutdown::Done => return true,
            Shutdown::Waiting => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                return false;
            }
            Shutdown::Idle => {}
        }
        if self.flow.close_confirmed {
            return self.close_request_or_wait(ctx);
        }
        if self.confirm_open() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return false;
        }
        let continuing =
            self.session.is_saving() || self.flow.close_waiting || self.flow.after_save.is_some();
        if !continuing && !self.session.is_dirty() {
            return self.close_request_or_wait(ctx);
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if continuing {
            self.flow.close_waiting = true;
        } else {
            self.flow.confirm = Some(Operation::Close);
        }
        false
    }

    /// 閉じる要求に対して、閉じると決めた後の終了の 1 段目を行う (`close_or_wait`)。 すぐ閉じられなければ、閉じる要求を
    /// 取り消し (ウィンドウを閉じず、UI スレッドで待たない)、描画を続けて `advance_shutdown` が終えるのを待つ。
    fn close_request_or_wait(&mut self, ctx: &egui::Context) -> bool {
        let closable = self.close_or_wait();
        if !closable {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        closable
    }

    /// 閉じると決めた後の終了の 1 段目 (閉じる要求を経ない終了でも同じ)。 実行中のジョブをキャンセルして終わるのを待ち、
    /// 自動保存の 1 段目を呼ぶ。 自動保存の書き込みも、残ったセッションを消すワーカー (「破棄する」の直後など) も
    /// 動いていなければ、2 段目まで済ませて `true` (閉じてよい) を返す。 動いていれば `Waiting` にして `false` を返し、
    /// `advance_shutdown` が終わるのを待つ (2 段目はどちらの完了も UI スレッドで待つため)。
    fn close_or_wait(&mut self) -> bool {
        // 上書きの確認の途中と、確認を待っている書き出しは始めない
        self.discard_export_questions();
        self.session.cancel_all_and_wait();
        self.session.begin_shutdown_autosave();
        if self.shutdown_blocked() {
            self.flow.shutdown = Shutdown::Waiting;
            return false;
        }
        self.session.shutdown_autosave();
        self.flow.shutdown = Shutdown::Done;
        true
    }

    /// 終了の 2 段目が UI スレッドで待つ処理 (自動保存の書き込み、残ったセッションを消すワーカー、セッションの
    /// `sources\` の掃除) が動いているか。
    fn shutdown_blocked(&self) -> bool {
        self.session.autosave_in_flight()
            || self.session.leftover_cleanup_running()
            || self.session.source_cleanup_running()
    }

    /// `shutdown_blocked` の処理の終わりを待っている終了を進める。 `poll` の後に毎回呼ぶ。
    /// 終わっていれば 2 段目を行い、閉じる操作を送る (届き直す閉じる要求はそのまま受け入れる)。
    pub(super) fn advance_shutdown(&mut self, ctx: &egui::Context) {
        if self.flow.shutdown == Shutdown::Waiting && !self.shutdown_blocked() {
            self.session.shutdown_autosave();
            self.flow.shutdown = Shutdown::Done;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// 終了の途中か (自動保存の書き込みを待っている、または 2 段目まで済ませた)。
    pub(super) fn shutting_down(&self) -> bool {
        self.flow.shutdown != Shutdown::Idle
    }

    /// 閉じる要求を経ない終了 (`on_exit`) で、まだ終えていない終了の処理を済ませ、自分のロックを外す。
    /// ウィンドウはもうないため、自動保存の書き込みの最中でも終わるのを待つ。
    pub(super) fn finish_shutdown(&mut self) {
        self.discard_export_questions();
        if self.flow.shutdown != Shutdown::Done {
            self.session.cancel_all_and_wait();
            self.session.begin_shutdown_autosave();
            self.session.shutdown_autosave();
            self.flow.shutdown = Shutdown::Done;
        }
        // 閉じる要求を経ていて 2 段目まで済んでいても、自分のロックはここで外す (eframe が `VoxApp` を捨てるとは限らない)
        self.session.release_instance_lock();
    }

    /// セッションの出来事のうち、プロジェクトの保存・開く・再リンクに関するものを扱う。
    pub(super) fn on_project_event(&mut self, event: SessionEvent, env: Env<'_>) {
        match event {
            SessionEvent::ProjectSaved { .. } => {
                // 保存の後は、最後に保存した版だけで変更の有無を見る
                self.flow.discarded = None;
                if let Some(request) = self.flow.save.take() {
                    // 進むかどうかは、出来事をすべて処理した後に決める (`continue_after_save`)
                    self.flow.after_save = request.then;
                }
            }
            SessionEvent::ProjectSaveFailed { path, error } => {
                self.errors.push(save_error_message(&path, &error));
                // 元の操作はやめる (アプリを終了せず、ドキュメントを変えない)
                self.drop_save_request();
            }
            SessionEvent::ProjectSourceNotSaved { source, document } => {
                // 名前は、画面でいちばん上に並ぶトラックのもの
                if let Some(track) = display_order(document.tracks())
                    .iter()
                    .find(|track| track.source == source)
                {
                    self.errors.push(source_not_saved_message(&track.name));
                }
                // 文を見ないまま進むと音声を失うおそれがあるので、保存に続く操作をやめる。 この出来事は同じ `poll` の
                // `ProjectSaved` の後に届くため、そこで入れた続きの操作は `continue_after_save` より先に消える
                let closing =
                    self.flow.close_waiting || self.flow.after_save == Some(Operation::Close);
                if closing {
                    // `continue_after_save` を通らないので、同じく、終了をやめて変更が残るときは開くのもやめる
                    self.commit_work_in_progress();
                    if self.session.is_dirty() {
                        self.abandon_opening();
                    }
                }
                // 切り替えの確認の「保存する」は、終了を待たせていても、開くのをやめる
                if self.flow.after_save == Some(Operation::Switch) {
                    self.abandon_opening();
                }
                self.flow.after_save = None;
                self.flow.close_waiting = false;
            }
            SessionEvent::ProjectOverwriteConfirmNeeded { path } => {
                self.flow.overwrite = Some(path);
            }
            SessionEvent::ProjectOpened { view, .. }
            | SessionEvent::ProjectRecovered { view, .. } => {
                self.flow.recent_open = None;
                self.reset_for_replacement(env.ctx, view);
            }
            SessionEvent::ProjectOpenFailed { path, failure } => {
                let from_recent = self.flow.recent_open.take();
                if matches!(failure, ProjectOpenFailure::FolderNotFound)
                    && from_recent.as_ref() == Some(&path)
                {
                    self.flow.missing_recent = Some(path);
                } else {
                    self.errors.push(open_failure_message(&path, &failure));
                }
            }
            SessionEvent::RelinkHashMismatch { .. } => {
                self.errors.push(relink_hash_mismatch_message());
            }
            SessionEvent::RelinkUnreadable { path, .. } => {
                self.errors.push(relink_unreadable_message(&path));
            }
            // 画面の状態は、フレームごとにセッションから読む
            SessionEvent::ProjectOpenedWithoutHistory | SessionEvent::RelinkCompleted { .. } => {}
            SessionEvent::AnalysisFailed {
                role,
                track_name,
                failure,
            } => {
                self.errors
                    .push(analysis_failed_message(role, &track_name, failure));
            }
            SessionEvent::KaraokeAnalysisFailed {
                track_name,
                failure,
            } => {
                self.errors
                    .push(karaoke_analysis_failed_message(&track_name, failure));
            }
            SessionEvent::VocalAlignmentFailed {
                track_name,
                failure,
            } => {
                self.errors
                    .push(vocal_alignment_failed_message(&track_name, failure));
            }
            SessionEvent::TrackAdded(_)
            | SessionEvent::LoadFailed(_)
            | SessionEvent::NoOutputDevice
            | SessionEvent::OutputUnusable { .. } => {}
            SessionEvent::ExportOverwriteConfirmNeeded { path } => {
                self.queue_export_overwrite_question(env.ctx, path);
            }
            SessionEvent::ExportCompleted {
                path,
                attenuation_tenths_db,
            } => {
                self.export.result = Some(ExportResult {
                    dest: path,
                    attenuation_tenths_db,
                });
            }
            SessionEvent::ExportFailed { path, failure } => {
                self.show_export_failure(env.ctx, &path, &failure);
            }
            // GPU の状態は、フレームごとにセッションから読む
            SessionEvent::GpuProbeFinished => {}
            SessionEvent::SeparationFailed {
                track_name,
                failure,
            } => {
                self.errors
                    .push(separation_failed_message(&track_name, failure));
            }
            SessionEvent::ModelDownloadFinished { model, result } => {
                if let ModelDownloadResult::Failed(failure) = result {
                    self.errors
                        .push(model_download_failure_message(model.display_name, failure));
                }
            }
            SessionEvent::SeparationModelBroken { model, removed } => {
                let message = if removed {
                    separation_model_broken_message
                } else {
                    separation_model_remove_failed_message
                };
                self.errors.push(message(model.display_name));
            }
        }
    }

    /// 出来事を処理した後に、保存に続く操作を進め、開き終えていれば切り替え、順番を待つ上書きの確認を出す。 保存に
    /// 続く操作と切り替えが、待っている確認より先に進む。
    pub(super) fn after_poll(&mut self, env: Env<'_>) {
        // 切り替わった、開くのに失敗した、開くのをやめた、のどれでも、「保存しない」の時点の状態を忘れる
        if !self.session.is_opening() {
            self.flow.discarded = None;
        }
        self.continue_after_save(env);
        self.advance_switch(env);
        self.show_waiting_export_question();
    }

    /// 開き終えた中身があれば、切り替える。 保存の最中、保存先の掃除の最中、ほかの確認の画面の表示中、保存に続く操作が
    /// 残っている間、終了の処理の間は待つ。 待つものがなくなったら、入力とドラッグの途中を確定し、変更が残っていれば
    /// 切り替えの確認を出す。 残っていなければ、間に `poll` も編集も挟まずに切り替える。
    fn advance_switch(&mut self, env: Env<'_>) {
        if !self.session.can_replace_now()
            || self.confirm_open()
            || self.shutting_down()
            || self.flow.close_waiting
            || self.flow.after_save.is_some()
        {
            return;
        }
        self.commit_work_in_progress();
        if self.session.is_dirty() && self.flow.discarded != Some(self.session.edit_state()) {
            self.flow.confirm = Some(Operation::Switch);
            return;
        }
        for event in self.session.replace_now() {
            self.on_project_event(event, env);
        }
        // 確認の答えから呼ばれたときは、このフレームの描画が済んでいる
        env.ctx.request_repaint();
    }

    /// 保存の後に続ける元の操作を進める。 続きの操作は 1 つだけで、後から選んだ終了を優先する。 保存の最中と、
    /// 別のプロジェクトへの上書きの確認の間は進めない。 新規・開く・切り替えは、確認のダイアログが閉じるまで待つ (終了は
    /// 待たない。 復旧の提案は待たない)。 進むときは、入力とドラッグの途中を確定してから、未保存の変更があれば確認を
    /// 出し直す。 終了の確認を出し直すときは、その時点で開くのをやめる。 切り替えは、ここでは外すだけにする。
    fn continue_after_save(&mut self, env: Env<'_>) {
        if self.session.is_saving() || self.flow.overwrite.is_some() {
            return;
        }
        if std::mem::take(&mut self.flow.close_waiting) {
            self.flow.after_save = Some(Operation::Close);
        }
        if self.flow.after_save != Some(Operation::Close) && self.confirm_open() {
            return;
        }
        if let Some(operation) = self.flow.after_save.take() {
            // 切り替えは、続く `advance_switch` が初めから決め直す (待つものがある間は、入力とドラッグを確定しない)
            if operation == Operation::Switch {
                return;
            }
            // 保存の最中に始めた入力とドラッグも、未保存の変更に数える
            self.commit_work_in_progress();
            // 終了の確認を出し直すときは、開くのもやめる (終了をやめた後に切り替えない)
            if operation == Operation::Close && self.session.is_dirty() {
                self.abandon_opening();
            }
            self.request_operation(operation, env);
        }
    }

    /// 開くのをやめる。 一覧から開いていた場合は、そのフォルダも忘れる。
    pub(super) fn abandon_opening(&mut self) {
        self.session.abandon_opening();
        self.flow.recent_open = None;
    }

    /// 始めた保存の要求を捨てる (保存の失敗、上書きの取りやめ)。 切り替えの確認の「保存する」の保存なら、開くのも
    /// やめる。
    pub(super) fn drop_save_request(&mut self) {
        let request = self.flow.save.take();
        if request.is_some_and(|request| request.then == Some(Operation::Switch)) {
            self.abandon_opening();
        }
    }

    /// 「ファイル」メニューの項目を実行する。
    pub(super) fn run_file_action(&mut self, action: FileAction, env: Env<'_>) {
        match action {
            FileAction::Quit => {
                self.flow.quit_requested = true;
                // 次の `logic_pass` で閉じる要求として扱う
                env.ctx.request_repaint();
            }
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
            FileAction::OpenRecent(path) => {
                if !self.session.is_saving() && !self.session.is_opening() {
                    self.request_operation(Operation::OpenRecent(path), env);
                }
            }
            FileAction::ClearRecent => self.session.clear_recent_projects(),
            FileAction::Export => self.open_export_window(env.ctx),
        }
    }

    /// 元の操作を、未保存の変更がなければそのまま実行し、あれば確認のダイアログを出す。
    fn request_operation(&mut self, operation: Operation, env: Env<'_>) {
        if self.session.is_dirty() {
            self.flow.confirm = Some(operation);
        } else {
            self.perform(operation, env);
        }
    }

    /// 確認を済ませた元の操作を実行する。
    pub(super) fn perform(&mut self, operation: Operation, env: Env<'_>) {
        match operation {
            Operation::Close => {
                // 保留した差し替えは適用せずに捨て、閉じる操作を進める
                self.session.discard_pending_replacement();
                self.flow.close_confirmed = true;
                if self.close_or_wait() {
                    env.ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
            Operation::New => {
                if self.session.new_project() {
                    self.reset_for_replacement(env.ctx, ViewSettings::default());
                    // 合わせる単位は、新規のときだけ起動時の値に戻す (開く・復旧では引き継ぐ)
                    self.vocal_editor.snap_unit = SnapUnit::default();
                }
            }
            Operation::Open => {
                let picked = match env.frame {
                    Some(frame) => self.dialog.pick_project_folder_modal(frame),
                    None => self.dialog.pick_project_folder(),
                };
                // 前に一覧から開いて取りやめたフォルダを、「開く…」で選んだ失敗が引き継がない
                self.flow.recent_open = None;
                if let Some(path) = picked {
                    self.session.open_project(path);
                }
            }
            Operation::OpenRecent(path) => {
                self.flow.recent_open = None;
                if self.session.open_project(path.clone()).is_some() {
                    self.flow.recent_open = Some(path);
                }
            }
            // 切り替えの確認の「保存しない」。 今の状態を覚えて切り替える (掃除が始まっていて切り替えられなければ、終わった
            // 後の `after_poll` が切り替える)
            Operation::Switch => {
                self.flow.discarded = Some(self.session.edit_state());
                self.advance_switch(env);
            }
        }
    }

    /// 保存用のダイアログで保存先を決めて保存を始める。 キャンセルしたら何もしない (`then` の元の操作もやめる。
    /// 切り替えなら、開くのもやめる)。
    pub(super) fn save_to_chosen_folder(&mut self, then: Option<Operation>, env: Env<'_>) {
        let picked = match env.frame {
            Some(frame) => self.dialog.pick_save_project_modal(frame),
            None => self.dialog.pick_save_project(),
        };
        match picked {
            Some(dir) => {
                self.start_save(dir, then);
            }
            None if then == Some(Operation::Switch) => self.abandon_opening(),
            None => {}
        }
    }

    /// 今の表示設定を写し取って、保存を始める。 始められなければ (保存の最中) `false`。
    pub(super) fn start_save(&mut self, dir: PathBuf, then: Option<Operation>) -> bool {
        let view = self.view_settings();
        let base_dir = std::env::current_dir().unwrap_or_default();
        let started = self
            .session
            .save_project(dir.clone(), view, base_dir, false);
        if started {
            self.flow.save = Some(SaveRequest { dir, view, then });
        }
        started
    }

    /// インスペクターの「再リンク」が押されていれば、ファイルを選ばせて再リンクのジョブを始める。
    pub(super) fn run_relink(&mut self, env: Env<'_>) {
        let Some(hash) = self.flow.relink.take() else {
            return;
        };
        let title = audio_title(None);
        let picked = match env.frame {
            Some(frame) => self.dialog.pick_audio_modal(frame, title),
            None => self.dialog.pick_audio(title),
        };
        if let Some(path) = picked {
            self.session.start_relink(hash, path);
        }
    }
}
