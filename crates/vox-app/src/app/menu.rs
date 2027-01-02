//! メニューバー。 9 つのメニューを左から並べ、各メニューの項目を組み立て、選ばれた項目を実行する。
//! メニューごとに組み立ての関数 (`file_menu` など) を持つ。
//! `VoxApp` の子モジュールのため、`VoxApp` の非公開のフィールドを読み書きできる。

use eframe::egui;
use vox_core::{Command, TrackId, TrackRole};

use super::VoxApp;
use super::project_flow::Env;
use crate::auto_correction::CorrectionRequest;
use crate::availability::Availability;
use crate::lower_pane::LowerTab;
use crate::menu_items::{self, SubmenuEntry};
use crate::menu_style;
use crate::panels;
use crate::project_menu::{FileAction, MenuState};
use crate::recent_menu::recent_labels;
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
use crate::side_pane::SidePaneMode;
use crate::timeline::ZoomAction;
use crate::toolbar::{self, ToolbarCommand};
use crate::track_list::role_label;
use crate::vocal_editor::vocal_editor_target;

/// 「編集」の「音符を分割」の理由。 分割はポインターの位置が要るため、この項目はいつも押せない。
const SPLIT_IN_MENU: &str =
    "分けたい所にポインターを合わせて S を押すか、右クリックの「ここで分割」を使ってください";

/// 「編集」メニューの項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditAction {
    Undo,
    Redo,
    /// 表示対象のトラックの音符をすべて選ぶ (Ctrl+A と同じ)。
    SelectAllNotes,
    /// 選んだ音符のうち、接して並ぶ列を 1 つにまとめる (J と同じ)。
    MergeNotes,
    /// 選んだ音符を無音にする (Delete と同じ)。
    MuteNotes,
    /// 選んだ音符を解析した値に戻す。
    ResetNotesToAnalysis,
}

/// 「トラック」メニューの項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TrackAction {
    /// その役割のトラックを読み込む。 ファイル選択ダイアログは、このフレームの最後に開く。
    Load(TrackRole),
    /// 選んでいるトラックを削除する。
    Delete,
}

/// 「解析」メニューの、解析や分離をし直す項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnalysisAction {
    /// 「テンポとキーを解析し直す」。 使うカラオケのテンポとキーの判定を始める。 ①-1 の `テンポとキーを判定する` と同じ操作。
    ReanalyzeTempoAndKey,
    /// 「歌い出しの位置を解析し直す」。 メニューを開いた時点の表示対象のボーカル (探索を始められるもの) の探索を始める。
    /// ①-2 の `歌い出しを合わせる` と同じ操作。
    ReanalyzeVocalPosition(TrackId),
    /// 「音符を解析し直す」。 メニューを開いた時点の表示対象のトラック (解析を始められるもの) の解析を始める。
    ReanalyzeNotes(TrackId),
    /// 「ボーカルを分離し直す」。 分離の対象 (`separation_target`) の分離を始める。 モデルがないときと GPU を調べ終わる
    /// 前は、待つ。
    SeparateVocals,
    /// 「お手本の音符を解析し直す」。 メニューを開いた時点の対象 (`reference_target`) の解析を始める。
    ReanalyzeReference(TrackId),
}

/// 「補正」メニューの項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CorrectionAction {
    /// 「ボーカルを自動補正」。 ①-3 の `補正する` と同じ操作。
    ApplyAll,
    /// 「補正を取り消す」。 ①-3 の `補正を取り消す` と同じ操作。
    ClearAll,
    /// 「手で直した音符も補正する…」。 確認の画面を開く。
    OverwriteManual,
}

/// 「トラック」メニューの、読み込みの項目 (上から) と、区切り線の位置。 `true` の項目の前に区切り線を置く。
const LOAD_ITEMS: [(TrackRole, bool); 4] = [
    (TrackRole::Karaoke, false),
    (TrackRole::CoverVocal, false),
    (TrackRole::OriginalMix, true),
    (TrackRole::OriginalVocal, false),
];

/// メニューバーで選ばれた項目。 実行は `run_menu_outcome` と、ダイアログを出す側 (`show_dialogs`) が行う。
#[derive(Default)]
pub(super) struct MenuOutcome {
    open_audio_settings: bool,
    open_cache_settings: bool,
    open_separation_models: bool,
    open_usage_window: bool,
    open_shortcut_window: bool,
    open_license_window: bool,
    open_version_window: bool,
    /// 「解析」の「テンポと拍子…」が選ばれた。
    open_tempo_window: bool,
    edit_action: Option<EditAction>,
    track_action: Option<TrackAction>,
    file_action: Option<FileAction>,
    analysis_action: Option<AnalysisAction>,
    correction_action: Option<CorrectionAction>,
    /// 「再生」で選ばれた操作。 ツールバーの同じ操作のボタンと同じ `ToolbarCommand` で表す。
    playback: Option<ToolbarCommand>,
    /// 「表示」の「拡大」「縮小」「全体を表示」で選ばれた操作。
    zoom: Option<ZoomAction>,
    /// 「表示」で選ばれた下段のタブ。
    lower_tab: Option<LowerTab>,
    /// 「表示」で選ばれた右ペインの表示。
    side_pane_mode: Option<SidePaneMode>,
}

impl MenuOutcome {
    /// 「トラック」の読み込みで選ばれた役割。
    pub(super) fn pending_role(&self) -> Option<TrackRole> {
        match self.track_action {
            Some(TrackAction::Load(role)) => Some(role),
            _ => None,
        }
    }
}

impl VoxApp {
    /// メニューバーを描き、選ばれた項目を返す。 Ctrl+S が押されていれば、「保存」が選ばれたものとして扱う。
    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) -> MenuOutcome {
        let mut outcome = MenuOutcome {
            file_action: std::mem::take(&mut self.flow.save_shortcut).then_some(FileAction::Save),
            ..MenuOutcome::default()
        };
        let menu_state = MenuState {
            saving: self.session.is_saving(),
            opening: self.session.is_opening(),
        };
        egui::Panel::top("menu_bar").show(ui, |ui| {
            menu_style::show_bar(ui, |ui| {
                menu_style::bar_button(ui, "ファイル", |ui| {
                    if let Some(action) = self.file_menu(ui, menu_state) {
                        outcome.file_action = Some(action);
                    }
                });
                menu_style::bar_button(ui, "編集", |ui| {
                    outcome.edit_action = self.edit_menu(ui);
                });
                menu_style::bar_button(ui, "トラック", |ui| {
                    outcome.track_action = self.track_menu(ui);
                });
                menu_style::bar_button(ui, "解析", |ui| {
                    self.analysis_menu(ui, &mut outcome);
                });
                menu_style::bar_button(ui, "補正", |ui| {
                    outcome.correction_action = self.correction_menu(ui);
                });
                menu_style::bar_button(ui, "再生", |ui| {
                    outcome.playback = self.playback_menu(ui);
                });
                menu_style::bar_button(ui, "表示", |ui| {
                    self.view_menu(ui, &mut outcome);
                });
                menu_style::bar_button(ui, "設定", |ui| {
                    Self::settings_menu(ui, &mut outcome);
                });
                menu_style::bar_button(ui, "ヘルプ", |ui| {
                    Self::help_menu(ui, &mut outcome);
                });
            });
        });
        outcome
    }

    /// 選ばれた項目のうち、メニューバーの直後に実行するもの (オーディオ設定、キャッシュ設定、分離のモデル、使い方、
    /// ショートカット一覧、ライセンス表記、バージョン情報を開く、テンポと拍子の画面を開く、編集、トラックの削除、ファイル、
    /// 解析し直し、補正、再生、表示) を、この順で実行する。
    /// 閉じる途中 (`closing`) のフレームでは、ファイルの操作と解析し直しと補正の操作を実行しない。
    pub(super) fn run_menu_outcome(&mut self, outcome: &MenuOutcome, closing: bool, env: Env<'_>) {
        if outcome.open_audio_settings {
            self.audio_settings.open(&mut self.session);
        }
        if outcome.open_cache_settings {
            self.cache_settings.open(&mut self.session);
        }
        if outcome.open_separation_models {
            let supported = self.separation_supported();
            self.separation_models.open(&mut self.session, supported);
        }
        if outcome.open_usage_window {
            self.usage_window.open(env.ctx);
        }
        if outcome.open_shortcut_window {
            self.shortcut_window.open(env.ctx);
        }
        if outcome.open_license_window {
            self.license_window.open();
        }
        if outcome.open_version_window {
            self.version_window.open(env.ctx, self.os_features.as_ref());
        }
        if outcome.open_tempo_window {
            self.tempo_window.open(env.ctx);
        }
        if let Some(action) = outcome.edit_action {
            self.run_edit_action(action);
        }
        if outcome.track_action == Some(TrackAction::Delete) {
            self.delete_selected_track();
        }
        if let Some(action) = outcome.file_action.clone().filter(|_| !closing) {
            self.run_file_action(action, env);
        }
        match outcome.analysis_action.filter(|_| !closing) {
            Some(AnalysisAction::ReanalyzeTempoAndKey) => {
                self.session.start_karaoke_analysis();
            }
            Some(AnalysisAction::ReanalyzeVocalPosition(track)) => {
                self.session.start_vocal_alignment(track);
            }
            Some(AnalysisAction::SeparateVocals) => self.separate_by_hand(),
            Some(AnalysisAction::ReanalyzeNotes(track)) => {
                self.session.start_analysis(track);
            }
            Some(AnalysisAction::ReanalyzeReference(track)) => {
                self.session.start_analysis(track);
            }
            None => {}
        }
        match outcome.correction_action.filter(|_| !closing) {
            Some(CorrectionAction::ApplyAll) => self.run_correction(CorrectionRequest::Apply),
            Some(CorrectionAction::ClearAll) => self.run_correction(CorrectionRequest::Clear),
            Some(CorrectionAction::OverwriteManual) => self.open_manual_overwrite(),
            None => {}
        }
        if let Some(command) = outcome.playback {
            self.run_toolbar_command(command);
        }
        self.run_view_outcome(outcome);
    }

    /// 「補正」メニューの全体の補正・取り消しが選ばれたものとして、`run_menu_outcome` を通して実行する (テスト用)。
    /// `closing` は、閉じる途中のフレームかどうか。
    #[cfg(test)]
    pub(crate) fn run_menu_correction_for_test(
        &mut self,
        ctx: &egui::Context,
        request: CorrectionRequest,
        closing: bool,
    ) {
        let action = match request {
            CorrectionRequest::Apply => CorrectionAction::ApplyAll,
            CorrectionRequest::Clear => CorrectionAction::ClearAll,
        };
        let outcome = MenuOutcome {
            correction_action: Some(action),
            ..MenuOutcome::default()
        };
        self.run_menu_outcome(&outcome, closing, Env { ctx, frame: None });
    }

    /// 「解析」メニューの解析し直す項目が選ばれたものとして、`run_menu_outcome` を通して実行する (テスト用)。
    /// `closing` は、閉じる途中のフレームかどうか。
    #[cfg(test)]
    pub(crate) fn run_menu_analysis_for_test(
        &mut self,
        ctx: &egui::Context,
        action: AnalysisAction,
        closing: bool,
    ) {
        let outcome = MenuOutcome {
            analysis_action: Some(action),
            ..MenuOutcome::default()
        };
        self.run_menu_outcome(&outcome, closing, Env { ctx, frame: None });
    }

    /// 「手で直した音符も補正する…」が選ばれたものとして、`run_menu_outcome` を通して実行する (テスト用)。
    /// `closing` は、閉じる途中のフレームかどうか。
    #[cfg(test)]
    pub(crate) fn run_menu_overwrite_for_test(&mut self, ctx: &egui::Context, closing: bool) {
        let outcome = MenuOutcome {
            correction_action: Some(CorrectionAction::OverwriteManual),
            ..MenuOutcome::default()
        };
        self.run_menu_outcome(&outcome, closing, Env { ctx, frame: None });
    }

    /// 「表示」で選ばれた項目 (拡大・縮小、下段のタブ、右ペインの表示) を実行する。
    fn run_view_outcome(&mut self, outcome: &MenuOutcome) {
        if let Some(action) = outcome.zoom {
            let project_len = self.project_len_sec();
            self.timeline.apply_zoom(action, project_len);
        }
        if let Some(tab) = outcome.lower_tab {
            self.lower_tab = tab;
        }
        if let Some(mode) = outcome.side_pane_mode {
            // 「詳細」から「ガイド」に切り替えたときの、入力中の欄の確定は、右ペインを描く側 (`show_side_pane`) が
            // 「ガイド」を描くときに行う。 右ペインの切り替えの見出しと同じ経路である
            self.side_pane_mode = mode;
            // 右ペインを隠していれば、選んだ表示で出す
            self.side_pane_toggle.visible = true;
        }
    }

    /// 「ファイル」メニューの項目を並べ、選ばれた項目を返す。 保存の最中は 4 つとも、開くジョブの最中は
    /// 「新規プロジェクト」と「開く…」と、「最近使ったプロジェクト」の一覧の項目を無効にする (「一覧をすべて消す」は無効にしない)。
    /// 「保存」にだけショートカットの表記を出す。
    fn file_menu(&self, ui: &mut egui::Ui, state: MenuState) -> Option<FileAction> {
        let mut action = None;
        let replace = state.replace();
        if menu_items::item(ui, "新規プロジェクト", replace, None) {
            action = Some(FileAction::New);
        }
        if menu_items::item(ui, "開く…", replace, None) {
            action = Some(FileAction::Open);
        }
        if let Some(recent_action) = self.recent_submenu(ui, replace) {
            action = Some(recent_action);
        }
        menu_style::separator(ui);
        let save_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::SaveProject));
        let save = state.save();
        if menu_items::item(ui, "保存", save, save_shortcut) {
            action = Some(FileAction::Save);
        }
        if menu_items::item(ui, "名前を付けて保存…", save, None) {
            action = Some(FileAction::SaveAs);
        }
        menu_style::separator(ui);
        if menu_items::item(ui, "MIX 音源を書き出す…", Availability::ENABLED, None) {
            action = Some(FileAction::Export);
        }
        menu_style::separator(ui);
        if menu_items::item(ui, "終了", Availability::ENABLED, None) {
            action = Some(FileAction::Quit);
        }
        action
    }

    /// 「最近使ったプロジェクト」のサブメニューを並べ、選ばれた項目を返す。 一覧が空のときは、選べない
    /// 「最近使ったプロジェクトはありません」、区切り線、選べない「一覧をすべて消す」。 空でないときは、一覧の項目
    /// (`replace` が押せなければ無効)、区切り線、「一覧をすべて消す」(いつでも有効)。
    fn recent_submenu(&self, ui: &mut egui::Ui, replace: Availability) -> Option<FileAction> {
        let recent = self.session.recent_projects();
        let labels = recent_labels(recent);
        let mut entries: Vec<SubmenuEntry<'_>> = Vec::new();
        if labels.is_empty() {
            // 項目の文がそのまま理由なので、ホバーの理由は出さない
            entries.push(SubmenuEntry::Item(
                "最近使ったプロジェクトはありません",
                Availability::when(false, || None),
            ));
        } else {
            entries.extend(
                labels
                    .iter()
                    .map(|label| SubmenuEntry::Item(label, replace)),
            );
        }
        entries.push(SubmenuEntry::Separator);
        let clear = self.clear_recent_availability();
        entries.push(SubmenuEntry::Item("一覧をすべて消す", clear));
        let chosen = menu_items::submenu_entries(ui, "最近使ったプロジェクト", &entries)?;
        match recent.get(chosen) {
            Some(path) => Some(FileAction::OpenRecent(path.clone())),
            None => Some(FileAction::ClearRecent),
        }
    }

    /// 「編集」メニューの項目を並べ、選ばれた項目を返す。 履歴がないときは「元に戻す」「やり直す」を無効にする。
    /// 「すべての音符を選択」は、表示対象のトラックが 1 つ以上の音符を持つときだけ有効にする。
    /// 「音符を結合」は、選んだ音符を結合できる (結合の計画がコマンドを返す) ときだけ、「音符を無音化」は、選んだ音符の
    /// どれかが無音でない (コマンドを今の版に試しに適用できる) ときだけ有効にする。 「音符を解析値に戻す」は、選んだ
    /// 音符のどれかが変わるときだけ有効にする。 「音符を分割」は常に無効で、押しても何も起きない。
    /// 選べない項目はどれもホバーで理由を出し、理由は `app/availability.rs` が決める。
    fn edit_menu(&self, ui: &mut egui::Ui) -> Option<EditAction> {
        let mut action = None;
        let undo_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::Undo));
        let undo = self.undo_availability();
        if menu_items::item(ui, "元に戻す", undo, undo_shortcut) {
            action = Some(EditAction::Undo);
        }
        let redo_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::Redo));
        let redo = self.redo_availability();
        if menu_items::item(ui, "やり直す", redo, redo_shortcut) {
            action = Some(EditAction::Redo);
        }
        menu_style::separator(ui);
        let select_all_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::SelectAllNotes));
        let select_all = self.select_all_availability();
        if menu_items::item(ui, "すべての音符を選択", select_all, select_all_shortcut) {
            action = Some(EditAction::SelectAllNotes);
        }
        // 「音符を分割」は、ポインターの位置が要るため常に無効 (S と音符のメニューの「ここで分割」で分割する)
        let split = Availability::disabled(SPLIT_IN_MENU);
        menu_items::item(ui, "音符を分割", split, None);
        let merge_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::MergeSelectedNotes));
        let merge = self.merge_availability();
        if menu_items::item(ui, "音符を結合", merge, merge_shortcut) {
            action = Some(EditAction::MergeNotes);
        }
        let mute_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::MuteSelectedNotes));
        let mute = self.mute_availability();
        if menu_items::item(ui, "音符を無音化", mute, mute_shortcut) {
            action = Some(EditAction::MuteNotes);
        }
        menu_style::separator(ui);
        let reset = self.reset_to_analysis_availability();
        if menu_items::item(ui, "音符を解析値に戻す", reset, None) {
            action = Some(EditAction::ResetNotesToAnalysis);
        }
        action
    }

    /// 「トラック」メニューの項目を並べ、選ばれた項目を返す。 トラックを選んでいないときは「トラックを削除」を無効にする。
    fn track_menu(&self, ui: &mut egui::Ui) -> Option<TrackAction> {
        let mut action = None;
        for (role, separated) in LOAD_ITEMS {
            if separated {
                menu_style::separator(ui);
            }
            let label = format!("{}を読み込む…", role_label(role));
            if menu_items::item(ui, &label, Availability::ENABLED, None) {
                action = Some(TrackAction::Load(role));
            }
        }
        menu_style::separator(ui);
        let delete = self.delete_track_availability();
        if menu_items::item(ui, "トラックを削除", delete, None) {
            action = Some(TrackAction::Delete);
        }
        action
    }

    /// 「解析」メニューの項目を並べ、選ばれた項目を `outcome` に入れる。
    /// - `テンポと拍子…` はいつでも有効で、「テンポと拍子」の画面を開く (`open_tempo_window`)
    /// - `テンポとキーを解析し直す` は、使うカラオケの判定を始められる (`Session::can_start_karaoke_analysis`) ときだけ有効
    /// - `歌い出しの位置を解析し直す` は、表示対象のボーカルの探索を始められる (`Session::can_start_vocal_alignment`)
    ///   ときだけ有効
    /// - `音符を解析し直す` は、表示対象のトラックを解析できる (`Session::can_start_analysis`) ときだけ有効
    /// - `ボーカルを分離し直す` は、分離を始められる (`separation_availability`) ときだけ有効
    /// - `お手本の音符を解析し直す` は、`reference_target` のトラックを解析できる (`Session::can_start_analysis`) ときだけ有効
    fn analysis_menu(&self, ui: &mut egui::Ui, outcome: &mut MenuOutcome) {
        if menu_items::item(ui, "テンポと拍子…", Availability::ENABLED, None) {
            outcome.open_tempo_window = true;
        }
        menu_style::separator(ui);
        let shown = vocal_editor_target(self.selection.track, self.session.committed_document());
        let judge = self.karaoke_analysis_availability();
        if menu_items::item(ui, "テンポとキーを解析し直す", judge, None) {
            outcome.analysis_action = Some(AnalysisAction::ReanalyzeTempoAndKey);
        }
        let position = self.vocal_alignment_availability(shown);
        if menu_items::item(ui, "歌い出しの位置を解析し直す", position, None) {
            outcome.analysis_action = shown.map(AnalysisAction::ReanalyzeVocalPosition);
        }
        let notes = self.reanalyze_notes_availability();
        if menu_items::item(ui, "音符を解析し直す", notes, None) {
            outcome.analysis_action = shown.map(AnalysisAction::ReanalyzeNotes);
        }
        let separate = self.separation_availability();
        if menu_items::item(ui, "ボーカルを分離し直す", separate, None) {
            outcome.analysis_action = Some(AnalysisAction::SeparateVocals);
        }
        let reference = self.reanalyze_reference_availability();
        if menu_items::item(ui, "お手本の音符を解析し直す", reference, None) {
            outcome.analysis_action = self
                .reference_target()
                .map(|track| AnalysisAction::ReanalyzeReference(track.id));
        }
    }

    /// 「補正」メニューの項目を並べ、選ばれた項目を返す。
    /// - `ボーカルを自動補正` と `補正を取り消す` は、ガイドの ①-3 の `補正する` と `補正を取り消す` と同じ条件で有効になり、
    ///   同じ操作 (`run_correction`) を実行する。 補正の強さとタイミングの強さは ①-3 で選んでいる値で、両方が `しない` の
    ///   とき、`ボーカルを自動補正` は無効 (`apply_correction_availability`)
    /// - `手で直した音符も補正する…` は、手で直した値を持つ音符 (`overwritable_note_count`) がどれかの歌ってみたボーカルに
    ///   1 つ以上あり、トランザクションの最中でないときだけ有効。 確認の画面を開く
    fn correction_menu(&self, ui: &mut egui::Ui) -> Option<CorrectionAction> {
        let mut action = None;
        let apply = self.apply_correction_availability();
        if menu_items::item(ui, "ボーカルを自動補正", apply, None) {
            action = Some(CorrectionAction::ApplyAll);
        }
        let overwrite = self.overwrite_manual_availability();
        if menu_items::item(ui, "手で直した音符も補正する…", overwrite, None) {
            action = Some(CorrectionAction::OverwriteManual);
        }
        menu_style::separator(ui);
        let clear = self.clear_correction_availability();
        if menu_items::item(ui, "補正を取り消す", clear, None) {
            action = Some(CorrectionAction::ClearAll);
        }
        action
    }

    /// 「再生」メニューの項目を並べ、選ばれた操作を返す。 4 つの有効な項目は、ツールバーの同じ操作のボタンと
    /// 同じ操作 (`run_toolbar_command`) で、「再生 / 一時停止」の名前は再生中かどうかによらない。
    /// 「ループ再生」は、オンの間チェックを付ける。 「再生 / 一時停止」にだけショートカットの表記を出す。
    /// 「比較して聴く」はラジオの項目 (比較なし・補正前・オリジナル。 オリジナルは無効)、「左右で比較」はチェック付きの項目で、
    /// どちらもツールバーの比較の部品と同じ操作 (`SetCompareTarget`・`SetSplitCompare`) を返す。
    fn playback_menu(&self, ui: &mut egui::Ui) -> Option<ToolbarCommand> {
        let mut command = None;
        let play_shortcut = Some(ShortcutTable::menu_text(ShortcutAction::PlayPause));
        let always = Availability::ENABLED;
        if menu_items::item(ui, "再生 / 一時停止", always, play_shortcut) {
            command = Some(ToolbarCommand::PlayPause);
        }
        if menu_items::item(ui, "停止", always, None) {
            command = Some(ToolbarCommand::Stop);
        }
        if menu_items::item(ui, "先頭へ", always, None) {
            command = Some(ToolbarCommand::ToStart);
        }
        menu_style::separator(ui);
        let looping = self.session.is_looping();
        if menu_items::check_item(ui, "ループ再生", always, looping) {
            command = Some(ToolbarCommand::SetLoop(!looping));
        }
        let loop_selection = self.loop_selection_availability();
        if menu_items::item(ui, "選択範囲をループ範囲にする", loop_selection, None) {
            command = Some(ToolbarCommand::LoopSelection);
        }
        let clear_loop = self.clear_loop_range_availability();
        if menu_items::item(ui, "ループ範囲を消す", clear_loop, None) {
            command = Some(ToolbarCommand::ClearLoopRange);
        }
        menu_style::separator(ui);
        // 比較の設定はツールバーと同じ値 (`Session`) を読み書きする。 「オリジナル」は Phase 4 まで無効
        let compare_target = self.session.compare_target();
        menu_style::submenu_button(ui, "比較して聴く", |ui| {
            for target in toolbar::COMPARE_TARGETS {
                let label = toolbar::compare_target_label(target);
                let enabled = toolbar::compare_target_availability(target);
                if menu_items::radio_item(ui, label, enabled, target == compare_target) {
                    command = Some(ToolbarCommand::SetCompareTarget(target));
                }
            }
        });
        let split_compare = self.session.split_compare();
        let hint = toolbar::SPLIT_COMPARE_HINT;
        if menu_items::described_check_item(ui, "左右で比較", always, split_compare, hint) {
            command = Some(ToolbarCommand::SetSplitCompare(!split_compare));
        }
        command
    }

    /// 「表示」メニューの項目を並べ、選ばれた項目を `outcome` に入れる。 下段のタブと右ペインの表示は、
    /// メニューを開いた時点の状態にチェックを付ける。 「お手本のピッチ」「ピッチカーブ」「声の大きさ」「小節と拍の線」と「パネル」のサブメニューの項目は、
    /// 表示を直接切り替える。
    fn view_menu(&mut self, ui: &mut egui::Ui, outcome: &mut MenuOutcome) {
        for tab in [LowerTab::VocalEditor, LowerTab::MixerTab] {
            let shown = self.lower_tab == tab;
            if menu_items::check_item(ui, tab.label(), Availability::ENABLED, shown) {
                outcome.lower_tab = Some(tab);
            }
        }
        menu_style::separator(ui);
        for mode in [SidePaneMode::Guide, SidePaneMode::Detail] {
            let shown = self.side_pane_mode == mode;
            if menu_items::check_item(ui, mode.label(), Availability::ENABLED, shown) {
                outcome.side_pane_mode = Some(mode);
            }
        }
        menu_style::separator(ui);
        // 「お手本のピッチ」は、ボーカル編集に重ねるお手本の音符の表示・非表示 (UI 状態で、保存しない)。 お手本がなくても
        // 切り替えられる
        let show_reference = self.vocal_editor.show_reference;
        if menu_items::check_item(ui, "お手本のピッチ", Availability::ENABLED, show_reference)
        {
            self.vocal_editor.show_reference = !self.vocal_editor.show_reference;
        }
        // 「ピッチカーブ」は、ボーカル編集のカーブの表示・非表示 (UI 状態で、保存しない)。 パネルの項目と同じく直接切り替える
        let show_curve = self.vocal_editor.show_curve;
        if menu_items::check_item(ui, "ピッチカーブ", Availability::ENABLED, show_curve) {
            self.vocal_editor.show_curve = !self.vocal_editor.show_curve;
        }
        // 「声の大きさ」は、ボーカル編集の下端の声の大きさのグラフの欄の出し入れ (UI 状態で、保存しない)
        let show_loudness = self.vocal_editor.show_loudness;
        if menu_items::check_item(ui, "声の大きさ", Availability::ENABLED, show_loudness) {
            self.vocal_editor.show_loudness = !self.vocal_editor.show_loudness;
        }
        // 「小節と拍の線」は、タイムラインとボーカル編集の線と、ルーラーの小節番号の出し入れ (UI 状態で、保存しない)
        let grid_lines = self.show_grid_lines;
        if menu_items::check_item(ui, "小節と拍の線", Availability::ENABLED, grid_lines) {
            self.show_grid_lines = !self.show_grid_lines;
        }
        menu_style::separator(ui);
        for (label, action) in [
            ("拡大", ZoomAction::ZoomIn),
            ("縮小", ZoomAction::ZoomOut),
            ("全体を表示", ZoomAction::FitAll),
        ] {
            if menu_items::item(ui, label, Availability::ENABLED, None) {
                outcome.zoom = Some(action);
            }
        }
        menu_style::separator(ui);
        menu_style::submenu_button(ui, "パネル", |ui| {
            panels::view_menu_items(
                ui,
                &mut [&mut self.track_list_toggle, &mut self.side_pane_toggle],
            );
        });
    }

    /// 「設定」メニューの項目を並べ、選ばれた項目 (「オーディオ設定…」「キャッシュ設定…」「ボーカル分離のモデル…」) を
    /// `outcome` に入れる。
    fn settings_menu(ui: &mut egui::Ui, outcome: &mut MenuOutcome) {
        let always = Availability::ENABLED;
        outcome.open_audio_settings = menu_items::item(ui, "オーディオ設定…", always, None);
        outcome.open_cache_settings = menu_items::item(ui, "キャッシュ設定…", always, None);
        outcome.open_separation_models =
            menu_items::item(ui, "ボーカル分離のモデル…", always, None);
    }

    /// 「ヘルプ」メニューの項目を並べ、選ばれた項目 (「使い方」「ショートカット一覧」「ライセンス表記」「バージョン情報」) を
    /// `outcome` に入れる。
    fn help_menu(ui: &mut egui::Ui, outcome: &mut MenuOutcome) {
        let always = Availability::ENABLED;
        outcome.open_usage_window = menu_items::item(ui, "使い方", always, None);
        outcome.open_shortcut_window = menu_items::item(ui, "ショートカット一覧", always, None);
        menu_style::separator(ui);
        outcome.open_license_window = menu_items::item(ui, "ライセンス表記", always, None);
        outcome.open_version_window = menu_items::item(ui, "バージョン情報", always, None);
    }

    /// 再生中なら一時停止し、そうでなければ再生する。
    /// ツールバーの再生のボタンと、Space が呼ぶ。
    pub(super) fn toggle_play_pause(&mut self) {
        if self.session.is_playing() {
            self.session.pause();
        } else {
            self.session.play();
            // 描画と描画の間に止まって、すぐ始めたときも、再生の始まりとして数える
            if self.session.is_playing() {
                self.timeline.paging.note_play_started();
            }
        }
    }

    /// 「編集」の操作を行う。 入力中の欄があれば、先に確定する。
    pub(super) fn run_edit_action(&mut self, action: EditAction) {
        self.commit_pending_input();
        match action {
            // 履歴が実際に動いたときだけ、補正の結果の文を消す
            EditAction::Undo => {
                if self.session.undo() {
                    self.correction_result = None;
                }
            }
            EditAction::Redo => {
                if self.session.redo() {
                    self.correction_result = None;
                }
            }
            EditAction::SelectAllNotes => self.select_all_notes(),
            EditAction::MergeNotes => {
                self.merge_selected_notes();
            }
            EditAction::MuteNotes => {
                self.set_selected_notes_muted(true);
            }
            EditAction::ResetNotesToAnalysis => {
                self.reset_selected_notes_to_analysis();
            }
        }
        self.clear_stale_selection();
    }

    /// 選んでいるトラックを削除する。 入力中の欄があれば、先に確定する。
    fn delete_selected_track(&mut self) {
        self.commit_pending_input();
        if let Some(track) = self.selection.track.take() {
            self.session.apply(Command::RemoveTrack { track });
        }
        self.clear_stale_selection();
    }
}
