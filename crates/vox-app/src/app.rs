//! アプリのルート。 画面の骨組み (メニュー、ツールバー、トラック一覧、タイムライン、ステータス表示) を組み立てる。

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect};
use vox_core::{Command, FrameOffset, MissingKind, Seconds, Session, SessionEvent, TrackId};

mod project_flow;

use project_flow::{Env, Flow};

use crate::audio_settings_window::AudioSettingsWindow;
use crate::error_window::ErrorWindow;
use crate::file_dialog::{FileDialog, RfdFileDialog};
use crate::inspector::{self, InspectorState, SliderLayout, SliderLayouts};
use crate::interaction::{
    DEFAULT_PANEL_WIDTH, MAX_PANEL_WIDTH, MIN_PANEL_WIDTH, TimelineEdit, offset_delta_samples,
};
use crate::local_offset::{LocalOffset, SystemLocalOffset};
use crate::messages::{
    load_error_message, missing_lane_text, no_output_device_message, output_unusable_message,
};
use crate::panels::{self, Edge, PanelToggle, ResizableWidth};
use crate::project_menu::{self, MenuState};
use crate::status;
use crate::timeline::{self, LaneDrag, LaneSource, TimelineRects, TimelineState, ToolbarAction};
use crate::track_list::{self, ROLE_LABELS, TrackListView};
use crate::transport_panel;
use crate::wheel::{WheelDelta, WheelModifiers};

/// 停止中 (再生もジョブもない間) に、次の描画を要求する間隔。 入力がなくても、オーディオ出力のワーカーの結果
/// (開き直しの成否、デバイスのエラー、設定の保存の失敗、デバイスの一覧の取り直し) が画面に出るようにする。
/// オーディオコールバックからは描画を要求しない。 100 ms より長い (f003 の U14)。
const IDLE_REPAINT_INTERVAL: Duration = Duration::from_millis(250);

/// インスペクターの幅 (px)。 既定、下限、上限。
const INSPECTOR_DEFAULT_WIDTH: f32 = 280.0;
const INSPECTOR_MIN_WIDTH: f32 = 200.0;
const INSPECTOR_MAX_WIDTH: f32 = 480.0;

/// ジョブの実行中に画面を更新する間隔の上限。
const JOB_REPAINT_INTERVAL: Duration = Duration::from_millis(100);

/// 直近の描画で置いた画面の部品の位置。 入力の当たり判定と、テストが読む値に使う。
#[derive(Debug, Default, Clone)]
pub struct Layout {
    pub toolbar: Option<Rect>,
    pub status: Option<Rect>,
    pub track_list: Option<Rect>,
    pub resize_handle: Option<Rect>,
    pub timeline: Option<Rect>,
    pub ruler: Option<Rect>,
    pub lanes: Option<Rect>,
    pub scrollbar: Option<Rect>,
    pub inspector: Option<Rect>,
    pub inspector_handle: Option<Rect>,
    pub volume_slider: Option<SliderLayout>,
    pub pan_slider: Option<SliderLayout>,
    /// トラック一覧の各行 (トラックの識別子と、背景を強調表示したか)。
    pub track_rows: Vec<(TrackId, bool)>,
    pub track_list_row_tops: Vec<f32>,
    pub lane_tops: Vec<f32>,
}

/// 1 フレームに届いた入力のうち、タイムラインとパネルが使うもの。 届いた順に処理する。
#[derive(Debug, Clone, Copy)]
enum InputEvent {
    Wheel(WheelModifiers, WheelDelta),
    Press(Pos2),
    Move(Pos2),
    Release(Pos2),
    /// ウィンドウがフォーカスを失った (離すイベントが来ないままドラッグが終わる場合がある)。
    FocusLost,
}

/// `modifiers` と `key` のキー押下を、修飾キーの完全一致で 1 つ取り出す。 `InputState::consume_key` は余分な
/// Shift を無視するため、Ctrl+Shift+Z を Ctrl+Z として扱ってしまう。
fn consume_exact(input: &mut egui::InputState, modifiers: Modifiers, key: Key) -> bool {
    let found = input.events.iter().position(|event| {
        matches!(
            event,
            Event::Key { key: pressed, pressed: true, modifiers: held, .. }
                if *pressed == key && held.matches_exact(modifiers)
        )
    });
    found.is_some_and(|index| {
        input.events.remove(index);
        true
    })
}

/// 「編集」メニューの項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditAction {
    Undo,
    Redo,
    DeleteTrack,
}

/// レーンのドラッグで開始位置補正を変えている間の状態。 トランザクションの対象のトラックと、ドラッグを
/// 始めたときの開始位置補正、そのトラックのソースのサンプルレート。
#[derive(Debug, Clone, Copy)]
struct LaneDragState {
    track: TrackId,
    base_offset: FrameOffset,
    sample_rate: u32,
}

pub struct VoxApp {
    session: Session,
    dialog: Box<dyn FileDialog>,
    timeline: TimelineState,
    track_list_width: ResizableWidth,
    track_list_toggle: PanelToggle,
    inspector_width: ResizableWidth,
    inspector_toggle: PanelToggle,
    /// トラック一覧で選んでいるトラック。 UI 状態で、ドキュメントにも履歴にも入れない。
    selected_track: Option<TrackId>,
    inspector: InspectorState,
    toolbar_toggle: PanelToggle,
    transport_toggle: PanelToggle,
    status_toggle: PanelToggle,
    errors: ErrorWindow,
    audio_settings: AudioSettingsWindow,
    layout: Layout,
    repaint_after: Option<Duration>,
    /// レーンのドラッグの最中の状態。 UI 状態で、ドキュメントにも履歴にも入れない。
    lane_drag: Option<LaneDragState>,
    /// プロジェクトの保存・開く・新規・閉じるの流れ (確認のダイアログを含む)。
    flow: Flow,
    /// 復旧の提案の日時を書式にする、ローカル時刻の時差の取得元 (提案を出す時点の時差を得る)。
    local_offset: Arc<dyn LocalOffset>,
}

impl VoxApp {
    /// `session` は、ウィンドウを出す前の起動処理 (設定の読み込みと出力のストリームを開く) を済ませたもの。
    pub fn new(_cc: &eframe::CreationContext<'_>, session: Session) -> Self {
        Self::with_parts(session, Box::new(RfdFileDialog))
    }

    pub fn with_parts(session: Session, dialog: Box<dyn FileDialog>) -> Self {
        Self {
            session,
            dialog,
            timeline: TimelineState::new(),
            track_list_width: ResizableWidth::new(
                Edge::Right,
                DEFAULT_PANEL_WIDTH,
                MIN_PANEL_WIDTH,
                MAX_PANEL_WIDTH,
            ),
            track_list_toggle: PanelToggle::shown("トラック一覧"),
            inspector_width: ResizableWidth::new(
                Edge::Left,
                INSPECTOR_DEFAULT_WIDTH,
                INSPECTOR_MIN_WIDTH,
                INSPECTOR_MAX_WIDTH,
            ),
            inspector_toggle: PanelToggle::shown("インスペクター"),
            selected_track: None,
            inspector: InspectorState::default(),
            toolbar_toggle: PanelToggle::shown("ツールバー"),
            transport_toggle: PanelToggle::shown("トランスポート"),
            status_toggle: PanelToggle::shown("ステータス表示"),
            errors: ErrorWindow::default(),
            audio_settings: AudioSettingsWindow::default(),
            layout: Layout::default(),
            repaint_after: None,
            lane_drag: None,
            flow: Flow::default(),
            local_offset: Arc::new(SystemLocalOffset),
        }
    }

    /// 時差の取得元を差し替える (テストが時差を与える)。
    #[cfg(test)]
    pub fn with_local_offset(mut self, local_offset: Arc<dyn LocalOffset>) -> Self {
        self.local_offset = local_offset;
        self
    }

    /// 描画の前に毎回行う処理 (出来事の処理、自動保存の判定、描画の要求)。 `eframe::App::logic` と `show` が呼ぶ。
    /// ウィンドウが最小化・非表示のときは `App::ui` が呼ばれず、これだけが呼ばれる。 自動保存の判定と終了の処理は
    /// ここで行い、描画に頼らない。
    pub fn logic_pass(&mut self, ctx: &egui::Context, frame: Option<&eframe::Frame>) {
        // ウィンドウを閉じる要求: 未保存の変更があれば確認し、保存の最中なら終わるのを待つ。 そのまま閉じてよいときは、
        // 実行中のジョブをキャンセルして終わるのを待ち、自動保存の書き込みが終わるまで待ってから閉じる操作を通す
        let passing = self.handle_close_request(ctx);

        // 描画のたびに呼ぶ。 読み込みの完了、出力のワーカーの結果、デバイスのエラーを受け取り、
        // UI からエンジンへのキューが満杯で送れなかった操作を送り直す (vox-core の `poll` の中で行う)。
        // 出来事は届いた順に処理する (ドキュメントの差し替えより前に、差し替える前のドキュメントのトラックの
        // 追加が届くことがあるが、差し替えで選択を外すため、選択は残らない)
        let env = Env { ctx, frame };
        for event in self.session.poll() {
            match event {
                SessionEvent::LoadFailed(error) => self.errors.push(load_error_message(&error)),
                SessionEvent::NoOutputDevice => self.errors.push(no_output_device_message()),
                SessionEvent::OutputUnusable { name } => {
                    self.errors.push(output_unusable_message(&name));
                }
                SessionEvent::TrackAdded(_) => {}
                other => self.on_project_event(other, env),
            }
        }
        self.after_poll(env);
        self.advance_shutdown(ctx);

        // 自動保存の判定。 表示設定を知らせてから判定する。 閉じる途中は新しく始めない
        if !self.shutting_down() {
            self.session.set_autosave_view(self.view_settings());
            self.session.autosave_tick();
        }
        self.flow.closing = passing || self.shutting_down();
        self.schedule_repaint(ctx);
    }

    /// 次の描画を要求する間隔を決める。 再生中は入力がなくても、描画のたびに間隔 0 で次の描画を要求し、再生位置の表示を
    /// 更新し続ける。 ジョブ・保存・自動保存の書き込み・復旧・終了の待ちの間は短い間隔、それ以外は長い間隔で要求し、
    /// 入力がなくても自動保存の判定と出来事の処理が進むようにする。
    fn schedule_repaint(&mut self, ctx: &egui::Context) {
        let session = &self.session;
        self.repaint_after = if session.is_playing() {
            ctx.request_repaint_after(Duration::ZERO);
            Some(Duration::ZERO)
        } else if session.has_running_jobs()
            || session.is_saving()
            || session.autosave_in_flight()
            || session.recovery_in_progress()
            || session.leftover_cleanup_running()
            || self.shutting_down()
        {
            ctx.request_repaint_after(JOB_REPAINT_INTERVAL);
            Some(JOB_REPAINT_INTERVAL)
        } else {
            ctx.request_repaint_after(IDLE_REPAINT_INTERVAL);
            Some(IDLE_REPAINT_INTERVAL)
        };
    }

    /// プロジェクトの長さ (秒)。 各トラックの終端の出力時刻 (フレーム数 + 開始位置補正) ÷ サンプルレートの最大
    /// (0 未満なら 0)。 ドラッグの最中は仮の版で数える。
    fn project_len_sec(&self) -> Seconds {
        self.session.project_seconds()
    }

    /// 1 フレーム分の処理 (`logic_pass` と `draw`)。 テストが使う。 実アプリでは eframe が `App::logic` と `App::ui` を
    /// 順に呼ぶ。 `frame` はファイル選択ダイアログの親ウィンドウ (テストでは `None`)。
    #[cfg(test)]
    pub fn show(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        let ctx = ui.ctx().clone();
        self.logic_pass(&ctx, frame);
        self.draw(ui, frame);
    }

    /// 1 フレーム分の描画。 `eframe::App::ui` が呼ぶ。 出来事の処理と自動保存の判定は `logic_pass` で済んでいる。
    fn draw(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        let ctx = ui.ctx().clone();
        let closing = self.flow.closing;
        let env = Env { ctx: &ctx, frame };

        self.clear_stale_selection();
        if self.shutting_down() {
            // 終了の待ちの間は、確認なしで編集を捨てないよう、入力を受け付けない (メニュー・パネルの部品も操作できない)
            ui.disable();
        } else {
            self.handle_input(&ctx);
        }

        let mut pending_role = None;
        let mut open_audio_settings = false;
        let mut edit_action = None;
        let mut file_action = std::mem::take(&mut self.flow.save_shortcut)
            .then_some(crate::project_menu::FileAction::Save);
        let menu_state = MenuState {
            saving: self.session.is_saving(),
            opening: self.session.is_opening(),
        };
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("ファイル", |ui| {
                    if let Some(action) = project_menu::items(ui, menu_state) {
                        file_action = Some(action);
                    }
                    ui.menu_button("音声を読み込む", |ui| {
                        for (label, role) in ROLE_LABELS {
                            if ui.button(label).clicked() {
                                pending_role = Some(role);
                                ui.close();
                            }
                        }
                    });
                });
                ui.menu_button("編集", |ui| {
                    edit_action = self.edit_menu_items(ui);
                });
                ui.menu_button("表示", |ui| {
                    panels::view_menu_items(
                        ui,
                        &mut [
                            &mut self.toolbar_toggle,
                            &mut self.track_list_toggle,
                            &mut self.inspector_toggle,
                            &mut self.transport_toggle,
                            &mut self.status_toggle,
                        ],
                    );
                });
                ui.menu_button("設定", |ui| {
                    if ui.button("オーディオ設定").clicked() {
                        open_audio_settings = true;
                        ui.close();
                    }
                });
            });
        });
        if open_audio_settings {
            self.audio_settings.open(&mut self.session);
        }
        if let Some(action) = edit_action {
            self.run_edit_action(action);
        }
        if let Some(action) = file_action.filter(|_| !closing) {
            self.run_file_action(action, env);
        }

        let project_len = self.project_len_sec();

        self.layout.toolbar = None;
        if self.toolbar_toggle.visible {
            let response = egui::Panel::top("toolbar").show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("拡大").clicked() {
                        self.timeline
                            .apply_toolbar(ToolbarAction::ZoomIn, project_len);
                    }
                    if ui.button("縮小").clicked() {
                        self.timeline
                            .apply_toolbar(ToolbarAction::ZoomOut, project_len);
                    }
                    if ui.button("全体を表示").clicked() {
                        self.timeline
                            .apply_toolbar(ToolbarAction::FitAll, project_len);
                    }
                });
            });
            self.layout.toolbar = Some(response.response.rect);
        }

        self.layout.status = None;
        if self.status_toggle.visible {
            let jobs = self.session.jobs();
            let notices = self.session.status_notices();
            let project = self.project_status();
            let response = egui::Panel::bottom("status")
                .show(ui, |ui| status::show(ui, &notices, &jobs, &project));
            self.layout.status = Some(response.response.rect);
            for id in response.inner {
                self.session.cancel_job(id);
            }
        }

        // トランスポートのパネルは、ステータス表示の上に置く (下の端のパネルは、先に置いたものが外側になる)
        if self.transport_toggle.visible {
            egui::Panel::bottom("transport")
                .show(ui, |ui| transport_panel::show(ui, &mut self.session));
        }

        // タイムラインの再生位置の縦線は、セッションの再生位置 (出力のフレーム番号 ÷ 出力のサンプルレート) に従う
        self.timeline.playhead = self.session.playhead_seconds();
        self.show_central(ui, project_len);

        self.errors.show(&ctx, self.proposal_open());
        self.audio_settings.show(&ctx, &mut self.session);
        self.show_modals(env);

        // ファイル選択ダイアログ (メニューの項目を選んだフレームの最後に開く)。
        // 読み込みを始めてから、再描画の間隔を決める。 閉じる要求のフレームでは、新しいジョブを始めない
        if let Some(role) = pending_role.filter(|_| !closing) {
            let picked = match frame {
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

        // 描画の中で始めたジョブ (読み込みなど) も数えて、次の描画の間隔を決め直す
        self.schedule_repaint(&ctx);
    }

    /// トラック一覧とタイムラインの領域を決めて描く。
    fn show_central(&mut self, ui: &mut egui::Ui, project_len: Seconds) {
        let track_list_visible = self.track_list_toggle.visible;
        let inspector_visible = self.inspector_toggle.visible;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let list_width = if track_list_visible {
                    self.track_list_width.width().min(rect.width())
                } else {
                    0.0
                };
                let list_rect = Rect::from_min_max(
                    rect.min,
                    Pos2::new(rect.left() + list_width, rect.bottom()),
                );
                let inspector_rect = Rect::from_min_max(
                    Pos2::new(
                        (rect.right() - self.inspector_width.width()).max(list_rect.right()),
                        rect.top(),
                    ),
                    rect.max,
                );
                let timeline_right = if inspector_visible {
                    inspector_rect.left()
                } else {
                    rect.right()
                };
                let timeline_rect = Rect::from_min_max(
                    Pos2::new(list_rect.right(), rect.top()),
                    Pos2::new(timeline_right, rect.bottom()),
                );
                let rects = TimelineRects::new(timeline_rect);
                let tracks = self.session.document().tracks().to_vec();
                self.timeline.set_geometry(
                    f64::from(timeline_rect.width()),
                    rects.view_height(),
                    tracks.len(),
                    project_len,
                );

                // 参照切れのソースを使うトラック (一覧の `参照切れ` と、レーンの理由の文)
                let missing: Vec<Option<MissingKind>> = tracks
                    .iter()
                    .map(|track| self.session.missing_source(&track.source))
                    .collect();
                let missing_flags: Vec<bool> = missing.iter().map(Option::is_some).collect();
                let notes: Vec<Option<String>> = missing
                    .iter()
                    .map(|kind| kind.as_ref().map(missing_lane_text))
                    .collect();

                self.layout.track_list_row_tops.clear();
                self.layout.track_rows.clear();
                self.layout.lane_tops.clear();
                self.layout.track_list = None;
                self.layout.resize_handle = None;
                if track_list_visible {
                    let view = TrackListView {
                        tracks: &tracks,
                        vertical_scroll: self.timeline.vertical_scroll,
                        selected: self.selected_track,
                        missing: &missing_flags,
                    };
                    let clicked = track_list::show(
                        ui,
                        list_rect,
                        &view,
                        &mut self.layout.track_list_row_tops,
                        &mut self.layout.track_rows,
                    );
                    if let Some(id) = clicked {
                        // 入力中の欄は、フォーカスを得たときに選んでいたトラックに確定してから、行のトラックを選ぶ
                        self.commit_pending_input();
                        self.selected_track = Some(id);
                    }
                    self.layout.track_list = Some(list_rect);
                    self.layout.resize_handle = Some(panels::handle_rect(list_rect, Edge::Right));
                }

                let lanes: Vec<Option<LaneSource<'_>>> = tracks
                    .iter()
                    .map(|track| {
                        // 非表示のトラックは、レーンの段を残して波形だけ描かない
                        if !track.visible {
                            return None;
                        }
                        let source = self.session.registry().get(&track.source)?;
                        Some(LaneSource {
                            source,
                            offset: track.offset,
                            samples: self.session.source_samples(&track.source)?,
                            peaks: self.session.peaks(&track.source)?,
                        })
                    })
                    .collect();
                timeline::paint(
                    ui,
                    &rects,
                    &self.timeline,
                    project_len,
                    &lanes,
                    &notes,
                    &mut self.layout.lane_tops,
                );
                self.layout.timeline = Some(rects.timeline);
                self.layout.ruler = Some(rects.ruler);
                self.layout.lanes = Some(rects.lanes);
                self.layout.scrollbar = Some(rects.scrollbar);

                self.layout.inspector = None;
                self.layout.inspector_handle = None;
                self.layout.volume_slider = None;
                self.layout.pan_slider = None;
                if inspector_visible {
                    self.clear_stale_selection();
                    let sliders = inspector::show(
                        ui,
                        inspector_rect,
                        &mut self.session,
                        self.selected_track,
                        &mut self.inspector,
                    );
                    self.layout.inspector = Some(inspector_rect);
                    self.layout.inspector_handle =
                        Some(panels::handle_rect(inspector_rect, Edge::Left));
                    self.layout.volume_slider = sliders.volume;
                    self.layout.pan_slider = sliders.pan;
                    if sliders.relink.is_some() {
                        self.flow.relink = sliders.relink;
                    }
                } else {
                    // 隠したら、入力中の欄は確定する
                    self.inspector.commit_pending(&mut self.session);
                }
            });
    }

    /// ホイール・押す・動かす・離すを、前のフレームで置いた部品の位置で振り分ける。
    /// イベントは届いた順に 1 つずつ処理する。 押した位置と、4 px の判定に使う動きは、
    /// 1 フレームにまとまっていても押したイベントと移動のイベントの位置による。
    fn handle_input(&mut self, ctx: &egui::Context) {
        self.handle_shortcuts(ctx);
        let (events, pos) = ctx.input(|i| {
            let events: Vec<InputEvent> = i.events.iter().filter_map(input_event).collect();
            (events, i.pointer.latest_pos())
        });

        let track_ids: Vec<TrackId> = self
            .session
            .document()
            .tracks()
            .iter()
            .map(|track| track.id)
            .collect();
        let tracks = track_ids.len();
        let project_len = self.project_len_sec();
        let timeline_left = self.layout.timeline.map(|r| r.left());
        let x_of = |pos: Pos2| timeline_left.map(|left| f64::from(pos.x - left));

        for event in events {
            match event {
                InputEvent::Wheel(modifiers, delta) => {
                    // ホイール: トラック一覧とタイムラインの上だけ。 ツールバー・メニュー・ステータス表示の上は無視する
                    let Some(pos) = pos.filter(|pos| panels::is_base_layer_at(ctx, *pos)) else {
                        continue;
                    };
                    let over_timeline = self.layout.timeline.is_some_and(|r| r.contains(pos));
                    let over_list = self.layout.track_list.is_some_and(|r| r.contains(pos));
                    if over_timeline || over_list {
                        let pointer_x = if over_timeline { x_of(pos) } else { None };
                        self.timeline
                            .on_wheel(modifiers, delta, pointer_x, tracks, project_len);
                    }
                }
                InputEvent::Press(pos) => {
                    if !panels::is_base_layer_at(ctx, pos) {
                        continue;
                    }
                    self.track_list_width.press(self.layout.resize_handle, pos);
                    self.inspector_width
                        .press(self.layout.inspector_handle, pos);
                    // 前のドラッグが離されずに残っていたら、新しい押しの前に確定する
                    self.finish_lane_drag();
                    let sliders = SliderLayouts {
                        volume: self.layout.volume_slider,
                        pan: self.layout.pan_slider,
                        relink: None,
                    };
                    // 押したスライダーにフォーカスを渡す (キー操作では値を変えない)
                    if let Some(id) =
                        self.inspector
                            .press(pos, &sliders, self.selected_track, &mut self.session)
                    {
                        ctx.memory_mut(|memory| memory.request_focus(id));
                    }
                    if let Some(rects) = self.timeline_rects() {
                        self.timeline.on_press(&rects, pos, &track_ids, project_len);
                    }
                }
                InputEvent::Move(pos) => {
                    self.track_list_width.move_to(pos);
                    self.inspector_width.move_to(pos);
                    self.inspector.move_to(pos.x, &mut self.session);
                    if let Some(x) = x_of(pos)
                        && let Some(drag) = self.timeline.on_move(x, project_len)
                    {
                        self.update_lane_drag(drag);
                    }
                }
                InputEvent::Release(pos) => {
                    self.track_list_width.move_to(pos);
                    self.track_list_width.release();
                    self.inspector_width.move_to(pos);
                    self.inspector_width.release();
                    self.inspector.release(pos.x, &mut self.session);
                    if let Some(x) = x_of(pos) {
                        if let Some(drag) = self.timeline.on_move(x, project_len) {
                            self.update_lane_drag(drag);
                        }
                        let edit = self.timeline.on_release(x, project_len);
                        self.apply_timeline_edit(edit);
                        self.finish_lane_drag();
                    }
                }
                InputEvent::FocusLost => {
                    // 離すイベントが来ないままドラッグが終わる。 トランザクションを開いたままにしない
                    self.finish_lane_drag();
                    self.inspector.finish_drag(&mut self.session);
                    self.timeline.cancel_press();
                    self.track_list_width.release();
                    self.inspector_width.release();
                }
            }
        }
        self.track_list_width
            .show_cursor(ctx, self.layout.resize_handle, pos);
        self.inspector_width
            .show_cursor(ctx, self.layout.inspector_handle, pos);
        // ドラッグで開始位置補正が変わると、プロジェクトの長さが変わる
        self.timeline.clamp(tracks, self.project_len_sec());
    }

    /// レーンのドラッグの、押した位置からの移動量を、開始位置補正のトランザクションに写す。 ドラッグになった
    /// 最初の動きでトランザクションを始め、動くたびに、始めたときの開始位置補正に移動量のサンプル数を足した
    /// 値を仮の版にする。 再生位置は変えない。
    fn update_lane_drag(&mut self, drag: LaneDrag) {
        if self.lane_drag.is_none() {
            // 押したトラック (識別子) を探す。 押してから動くまでに消えていたら、何もしない
            let Some(track) = self
                .session
                .document()
                .tracks()
                .iter()
                .find(|track| track.id == drag.track)
                .cloned()
            else {
                return;
            };
            let Some(source) = self.session.registry().get(&track.source) else {
                return;
            };
            let sample_rate = source.sample_rate;
            if !self.session.begin_transaction(track.id) {
                return;
            }
            self.lane_drag = Some(LaneDragState {
                track: track.id,
                base_offset: track.offset,
                sample_rate,
            });
        }
        let Some(state) = self.lane_drag else {
            return;
        };
        let delta = offset_delta_samples(
            drag.delta_px,
            self.timeline.viewport.pixels_per_second,
            state.sample_rate,
        );
        self.session.update_transaction(Command::SetOffset {
            track: state.track,
            samples: state.base_offset.saturating_add(delta),
        });
    }

    /// レーンのドラッグが続いていれば、トランザクションを確定する (変わっていなければ履歴に積まない)。
    fn finish_lane_drag(&mut self) {
        if self.lane_drag.take().is_some() {
            self.session.commit_transaction();
        }
    }

    /// Ctrl+Z と Ctrl+Y。 文字列や数値の入力欄にフォーカスがあるときは、その入力欄の中の取り消し・やり直しに
    /// 任せ、ドキュメントの Undo/Redo はしない。 トランザクションの最中は vox-core が何もしない。
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // 確認のダイアログの表示中は、ショートカットを受け付けない
        if self.modal_open() {
            return;
        }
        // Ctrl+S は、入力欄にフォーカスがあるときも効く (確定してから保存するのは、実行する側が行う)
        if ctx.input_mut(|input| consume_exact(input, Modifiers::COMMAND, Key::S)) {
            // 保存の最中は何もしない (入力欄の確定もしない)
            if !self.session.is_saving() {
                self.flow.save_shortcut = true;
            }
            return;
        }
        if ctx.text_edit_focused() {
            return;
        }
        let (undo, redo) = ctx.input_mut(|input| {
            (
                consume_exact(input, Modifiers::COMMAND, Key::Z),
                consume_exact(input, Modifiers::COMMAND, Key::Y),
            )
        });
        if undo {
            self.run_edit_action(EditAction::Undo);
        } else if redo {
            self.run_edit_action(EditAction::Redo);
        }
    }

    /// 「編集」メニューの項目を並べ、選ばれた項目を返す。 履歴がないときは「元に戻す」「やり直す」を、
    /// トラックを選んでいないときは「トラックを削除」を無効にする。
    fn edit_menu_items(&self, ui: &mut egui::Ui) -> Option<EditAction> {
        let mut action = None;
        let items = [
            (
                "元に戻す",
                "Ctrl+Z",
                self.session.can_undo(),
                EditAction::Undo,
            ),
            (
                "やり直す",
                "Ctrl+Y",
                self.session.can_redo(),
                EditAction::Redo,
            ),
        ];
        for (label, shortcut, enabled, item_action) in items {
            let response =
                ui.add_enabled(enabled, egui::Button::new(label).shortcut_text(shortcut));
            // ショートカットの文字を含めず、項目の名前だけを読み上げの名前にする
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label)
            });
            if response.clicked() {
                action = Some(item_action);
                ui.close();
            }
        }
        ui.separator();
        if ui
            .add_enabled(
                self.selected_track.is_some(),
                egui::Button::new("トラックを削除"),
            )
            .clicked()
        {
            action = Some(EditAction::DeleteTrack);
            ui.close();
        }
        action
    }

    /// 「編集」の操作を行う。 入力中の欄があれば、先に確定する。
    fn run_edit_action(&mut self, action: EditAction) {
        self.commit_pending_input();
        match action {
            EditAction::Undo => {
                self.session.undo();
            }
            EditAction::Redo => {
                self.session.redo();
            }
            EditAction::DeleteTrack => {
                if let Some(track) = self.selected_track.take() {
                    self.session.apply(Command::RemoveTrack { track });
                }
            }
        }
        self.clear_stale_selection();
    }

    /// 入力中の欄があれば、フォーカスを得たときに選んでいたトラックに確定する。
    fn commit_pending_input(&mut self) {
        self.inspector.commit_pending(&mut self.session);
    }

    /// 選んでいるトラックが版から消えていたら (削除、Undo/Redo) 選択を外す。
    fn clear_stale_selection(&mut self) {
        if let Some(id) = self.selected_track
            && !self
                .session
                .document()
                .tracks()
                .iter()
                .any(|track| track.id == id)
        {
            self.selected_track = None;
        }
    }

    /// 時間ルーラー・レーンの操作を、再生の制御に写す。 クリックは再生位置の移動 (範囲選択は消える)、
    /// ルーラーのドラッグは範囲選択 (範囲指定再生の範囲になる)。
    fn apply_timeline_edit(&mut self, edit: TimelineEdit) {
        match edit {
            TimelineEdit::None => {}
            TimelineEdit::Seek { time_sec } => {
                self.session.set_selection(None);
                self.session.seek(time_sec);
            }
            TimelineEdit::Select(selection) => self
                .session
                .set_selection(Some((selection.start_sec, selection.end_sec))),
            TimelineEdit::ClearSelection => self.session.set_selection(None),
        }
    }

    /// 前のフレームで置いたタイムラインの領域。
    fn timeline_rects(&self) -> Option<TimelineRects> {
        self.layout.timeline.map(TimelineRects::new)
    }

    /// テストが、画面の操作を通さずに表示開始時刻を置く。
    #[cfg(test)]
    pub fn set_view_start(&mut self, start_sec: Seconds) {
        self.timeline.viewport.start_sec = start_sec;
    }

    #[cfg(test)]
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// テストが、画面の操作を通さずにセッションを操作する (偽のデバイスの待ちなど)。
    #[cfg(test)]
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    #[cfg(test)]
    pub fn viewport(&self) -> crate::viewport::Viewport {
        self.timeline.viewport
    }

    #[cfg(test)]
    pub fn vertical_scroll(&self) -> f64 {
        self.timeline.vertical_scroll
    }

    #[cfg(test)]
    pub fn timeline_width(&self) -> f64 {
        self.timeline.viewport.width_px
    }

    #[cfg(test)]
    pub fn lanes_view_height(&self) -> f64 {
        self.timeline.view_height
    }

    /// トラック一覧の幅 (px)。 隠しているときは 0。
    #[cfg(test)]
    pub fn track_list_width(&self) -> f64 {
        if self.track_list_toggle.visible {
            f64::from(self.track_list_width.width())
        } else {
            0.0
        }
    }

    /// 直近の描画で要求した再描画の間隔。 要求していなければ `None`。
    #[cfg(test)]
    pub fn requested_repaint_after(&self) -> Option<Duration> {
        self.repaint_after
    }

    #[cfg(test)]
    pub fn playhead(&self) -> Seconds {
        self.timeline.playhead
    }

    #[cfg(test)]
    pub fn selection(&self) -> Option<(Seconds, Seconds)> {
        self.timeline
            .selection
            .map(|selection| (selection.start_sec, selection.end_sec))
    }

    #[cfg(test)]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    #[cfg(test)]
    pub fn error_messages(&self) -> &[String] {
        self.errors.messages()
    }

    /// 選んでいるトラック。
    #[cfg(test)]
    pub fn selected_track(&self) -> Option<TrackId> {
        self.selected_track
    }

    /// トラック一覧で、そのトラックの行の背景を強調表示しているか。
    #[cfg(test)]
    pub fn track_row_highlighted(&self, id: TrackId) -> bool {
        self.layout
            .track_rows
            .iter()
            .any(|(row, highlighted)| *row == id && *highlighted)
    }

    /// 音量のスライダーの、値が動く範囲の左端と右端の x。
    #[cfg(test)]
    pub fn volume_slider_range(&self) -> (f32, f32) {
        self.layout
            .volume_slider
            .map_or((0.0, 0.0), |slider| (slider.x0, slider.x1))
    }

    /// パンのスライダーの、値が動く範囲の左端と右端の x。
    #[cfg(test)]
    pub fn pan_slider_range(&self) -> (f32, f32) {
        self.layout
            .pan_slider
            .map_or((0.0, 0.0), |slider| (slider.x0, slider.x1))
    }

    /// インスペクターの幅 (px)。 隠しているときは 0。
    #[cfg(test)]
    pub fn inspector_width(&self) -> f64 {
        if self.inspector_toggle.visible {
            f64::from(self.inspector_width.width())
        } else {
            0.0
        }
    }

    /// 横スクロールバーのつまみの (左端の x, 長さ)。
    #[cfg(test)]
    pub fn scrollbar_thumb(&self) -> (f64, f64) {
        self.timeline.viewport.thumb(self.project_len_sec())
    }
}

/// egui のイベントのうち、タイムラインとパネルが使うものを `InputEvent` にする。
fn input_event(event: &Event) -> Option<InputEvent> {
    match event {
        Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } => {
            // egui の垂直成分は、ホイールを奥へ回すと正。 手前 (下) を正にそろえるため符号を逆にする
            let toward_user = -f64::from(delta.y);
            if toward_user == 0.0 {
                return None;
            }
            let delta = match unit {
                MouseWheelUnit::Point => WheelDelta::Pixels(toward_user),
                MouseWheelUnit::Line | MouseWheelUnit::Page => WheelDelta::Lines(toward_user),
            };
            Some(InputEvent::Wheel(
                WheelModifiers::from_flags(modifiers.ctrl || modifiers.command, modifiers.shift),
                delta,
            ))
        }
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            ..
        } => Some(if *pressed {
            InputEvent::Press(*pos)
        } else {
            InputEvent::Release(*pos)
        }),
        Event::PointerMoved(pos) => Some(InputEvent::Move(*pos)),
        Event::WindowFocused(false) => Some(InputEvent::FocusLost),
        _ => None,
    }
}

impl eframe::App for VoxApp {
    /// 描画の前に、出来事の処理・自動保存の判定・終了の処理をする。 ウィンドウが最小化されて `ui` が呼ばれない間も、
    /// 次の描画の要求で呼ばれる。
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.logic_pass(ctx, Some(frame));
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.draw(ui, Some(frame));
    }

    /// 終了するとき。 閉じる要求を経ない終了でも、実行中のジョブをキャンセルして一時ファイルを消し、自動保存の
    /// セッションのフォルダを片付ける (閉じる要求を経ていれば、済んでいる)。
    fn on_exit(&mut self) {
        self.finish_shutdown();
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;
    use vox_core::Session;

    use super::*;
    use crate::file_dialog::FileDialog;

    struct NoDialog;

    impl FileDialog for NoDialog {
        fn pick_audio(&mut self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_save_project(&mut self) -> Option<std::path::PathBuf> {
            None
        }

        fn pick_project_folder(&mut self) -> Option<std::path::PathBuf> {
            None
        }
    }

    #[test]
    fn g1_app_renders_three_frames() {
        let dir = std::env::temp_dir().join(format!("utattemix-g1-{}", std::process::id()));
        // 偽のデバイスと一時フォルダの設定で動かす (実デバイスと利用者の設定には触れない)
        let config = vox_core::SessionConfig {
            cache_dir: dir.clone(),
            output: std::sync::Arc::new(vox_core::FakeOutput::new(vec![vox_core::fake_device(
                "Speakers (Test)",
                true,
            )])),
            settings_dir: dir.join("settings"),
            ..Default::default()
        };
        let mut app = VoxApp::with_parts(Session::new(config), Box::new(NoDialog));
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 600.0))
            .allow_missing_glyphs()
            .build_ui(|ui| app.show(ui, None));
        harness.run_steps(3);
        let used = harness.ctx.globally_used_rect();
        assert_eq!(used.size(), egui::vec2(800.0, 600.0));
        let _ = std::fs::remove_dir_all(dir);
    }
}
