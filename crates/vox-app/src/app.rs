//! アプリのルート。 画面の骨組み (メニュー、ツールバー、トラック一覧、タイムライン、ステータス表示) を組み立てる。

use std::time::Duration;

use eframe::egui::{self, Event, MouseWheelUnit, PointerButton, Pos2, Rect};
use vox_core::{Session, SessionEvent};

use crate::audio_settings_window::AudioSettingsWindow;
use crate::error_window::ErrorWindow;
use crate::file_dialog::{FileDialog, RfdFileDialog};
use crate::interaction::TimelineEdit;
use crate::messages::{load_error_message, no_output_device_message, output_unusable_message};
use crate::panels::{self, Edge, PanelToggle, ResizableWidth};
use crate::status;
use crate::timeline::{self, LaneSource, TimelineRects, TimelineState, ToolbarAction};
use crate::track_list::{self, ROLE_LABELS};
use crate::transport_panel;
use crate::wheel::{WheelDelta, WheelModifiers};

/// 停止中 (再生もジョブもない間) に、次の描画を要求する間隔。 入力がなくても、オーディオ出力のワーカーの結果
/// (開き直しの成否、デバイスのエラー、設定の保存の失敗、デバイスの一覧の取り直し) が画面に出るようにする。
/// オーディオコールバックからは描画を要求しない。 100 ms より長い (f003 の U14)。
const IDLE_REPAINT_INTERVAL: Duration = Duration::from_millis(250);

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
}

pub struct VoxApp {
    session: Session,
    dialog: Box<dyn FileDialog>,
    timeline: TimelineState,
    track_list_width: ResizableWidth,
    track_list_toggle: PanelToggle,
    toolbar_toggle: PanelToggle,
    transport_toggle: PanelToggle,
    status_toggle: PanelToggle,
    errors: ErrorWindow,
    audio_settings: AudioSettingsWindow,
    layout: Layout,
    repaint_after: Option<Duration>,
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
            track_list_width: ResizableWidth::new(Edge::Right),
            track_list_toggle: PanelToggle::shown("トラック一覧"),
            toolbar_toggle: PanelToggle::shown("ツールバー"),
            transport_toggle: PanelToggle::shown("トランスポート"),
            status_toggle: PanelToggle::shown("ステータス表示"),
            errors: ErrorWindow::default(),
            audio_settings: AudioSettingsWindow::default(),
            layout: Layout::default(),
            repaint_after: None,
        }
    }

    /// プロジェクトの長さ (秒)。 すべてのトラックのソースの長さの最大。
    fn project_len_sec(&self) -> f64 {
        self.session
            .document()
            .tracks()
            .iter()
            .filter_map(|track| self.session.registry().get(&track.source))
            .map(|source| source.frames as f64 / f64::from(source.sample_rate))
            .fold(0.0, f64::max)
    }

    /// 1 フレーム分の描画。 `eframe::App::ui` とテストが同じ関数を使う。
    /// `frame` はファイル選択ダイアログの親ウィンドウ (テストでは `None`)。
    pub fn show(&mut self, ui: &mut egui::Ui, frame: Option<&eframe::Frame>) {
        let ctx = ui.ctx().clone();

        // ウィンドウを閉じる要求: 実行中のジョブをキャンセルして終わるのを待ち、閉じる操作はそのまま通す。
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing {
            self.session.cancel_all_and_wait();
        }

        // 描画のたびに呼ぶ。 読み込みの完了、出力のワーカーの結果、デバイスのエラーを受け取り、
        // UI からエンジンへのキューが満杯で送れなかった操作を送り直す (vox-core の `poll` の中で行う)
        for event in self.session.poll() {
            match event {
                SessionEvent::LoadFailed(error) => self.errors.push(load_error_message(&error)),
                SessionEvent::NoOutputDevice => self.errors.push(no_output_device_message()),
                SessionEvent::OutputUnusable { name } => {
                    self.errors.push(output_unusable_message(&name));
                }
                SessionEvent::TrackAdded(_) => {}
            }
        }

        self.handle_input(&ctx);

        let mut pending_role = None;
        let mut open_audio_settings = false;
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("ファイル", |ui| {
                    ui.menu_button("音声を読み込む", |ui| {
                        for (label, role) in ROLE_LABELS {
                            if ui.button(label).clicked() {
                                pending_role = Some(role);
                                ui.close();
                            }
                        }
                    });
                });
                ui.menu_button("表示", |ui| {
                    panels::view_menu_items(
                        ui,
                        &mut [
                            &mut self.toolbar_toggle,
                            &mut self.track_list_toggle,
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
            let response =
                egui::Panel::bottom("status").show(ui, |ui| status::show(ui, &notices, &jobs));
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

        self.errors.show(&ctx);
        self.audio_settings.show(&ctx, &mut self.session);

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

        // 再生中は入力がなくても、描画のたびに間隔 0 で次の描画を要求し、再生位置の表示を更新し続ける
        self.repaint_after = if self.session.is_playing() {
            ctx.request_repaint_after(Duration::ZERO);
            Some(Duration::ZERO)
        } else if self.session.has_running_jobs() {
            ctx.request_repaint_after(JOB_REPAINT_INTERVAL);
            Some(JOB_REPAINT_INTERVAL)
        } else {
            ctx.request_repaint_after(IDLE_REPAINT_INTERVAL);
            Some(IDLE_REPAINT_INTERVAL)
        };
    }

    /// トラック一覧とタイムラインの領域を決めて描く。
    fn show_central(&mut self, ui: &mut egui::Ui, project_len: f64) {
        let track_list_visible = self.track_list_toggle.visible;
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
                let timeline_rect =
                    Rect::from_min_max(Pos2::new(list_rect.right(), rect.top()), rect.max);
                let rects = TimelineRects::new(timeline_rect);
                let tracks = self.session.document().tracks().to_vec();
                self.timeline.set_geometry(
                    f64::from(timeline_rect.width()),
                    rects.view_height(),
                    tracks.len(),
                    project_len,
                );

                self.layout.track_list_row_tops.clear();
                self.layout.lane_tops.clear();
                self.layout.track_list = None;
                self.layout.resize_handle = None;
                if track_list_visible {
                    track_list::show(
                        ui,
                        list_rect,
                        &tracks,
                        self.timeline.vertical_scroll,
                        &mut self.layout.track_list_row_tops,
                    );
                    self.layout.track_list = Some(list_rect);
                    self.layout.resize_handle = Some(panels::handle_rect(list_rect, Edge::Right));
                }

                let lanes: Vec<Option<LaneSource<'_>>> = tracks
                    .iter()
                    .map(|track| {
                        let source = self.session.registry().get(&track.source)?;
                        Some(LaneSource {
                            source,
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
                    &mut self.layout.lane_tops,
                );
                self.layout.timeline = Some(rects.timeline);
                self.layout.ruler = Some(rects.ruler);
                self.layout.lanes = Some(rects.lanes);
                self.layout.scrollbar = Some(rects.scrollbar);
            });
    }

    /// ホイール・押す・動かす・離すを、前のフレームで置いた部品の位置で振り分ける。
    /// イベントは届いた順に 1 つずつ処理する。 押した位置と、4 px の判定に使う動きは、
    /// 1 フレームにまとまっていても押したイベントと移動のイベントの位置による。
    fn handle_input(&mut self, ctx: &egui::Context) {
        let (events, pos) = ctx.input(|i| {
            let events: Vec<InputEvent> = i.events.iter().filter_map(input_event).collect();
            (events, i.pointer.latest_pos())
        });

        let tracks = self.session.document().tracks().len();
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
                    if let Some(rects) = self.timeline_rects() {
                        self.timeline.on_press(&rects, pos, project_len);
                    }
                }
                InputEvent::Move(pos) => {
                    self.track_list_width.move_to(pos);
                    if let Some(x) = x_of(pos) {
                        self.timeline.on_move(x, project_len);
                    }
                }
                InputEvent::Release(pos) => {
                    self.track_list_width.move_to(pos);
                    self.track_list_width.release();
                    if let Some(x) = x_of(pos) {
                        self.timeline.on_move(x, project_len);
                        let edit = self.timeline.on_release(x, project_len);
                        self.apply_timeline_edit(edit);
                    }
                }
            }
        }
        self.track_list_width
            .show_cursor(ctx, self.layout.resize_handle, pos);
        self.timeline.clamp(tracks, project_len);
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
    pub fn playhead(&self) -> f64 {
        self.timeline.playhead
    }

    #[cfg(test)]
    pub fn selection(&self) -> Option<(f64, f64)> {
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
        _ => None,
    }
}

impl eframe::App for VoxApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.show(ui, Some(frame));
    }

    /// 終了するとき。 閉じる要求を経ない終了でも、実行中のジョブをキャンセルして一時ファイルを消す。
    fn on_exit(&mut self) {
        self.session.cancel_all_and_wait();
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
