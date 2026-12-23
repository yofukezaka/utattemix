//! パネルの表示切替とサイズ変更の共用コード。
//!
//! 後の feature で加えるパネル (右ペインなど) も、「表示」>「パネル」の項目 (`PanelToggle`) と
//! 幅の変更 (`ResizableWidth`) をここから使う。 パネルごとに別の実装を作らない。
//! トラック一覧は 120 px 以上 480 px 以下 (既定 200 px)、右ペインは 200 px 以上 480 px 以下 (既定 280 px。 Phase 1 のインスペクターの幅と同じ)。

use eframe::egui::{self, Context, Order, Pos2, Rect};
use vox_core::Session;

use crate::edit_tool::{CancelKind, EditTool, ToolState};
use crate::menu_items;

/// 「表示」>「パネル」のチェック付きの項目に対応するパネル。 チェックを外すとパネルを隠す。
pub struct PanelToggle {
    /// メニューの項目の文言。
    pub label: &'static str,
    pub visible: bool,
}

impl PanelToggle {
    /// 表示した状態の `PanelToggle`。
    pub fn shown(label: &'static str) -> Self {
        Self {
            label,
            visible: true,
        }
    }
}

/// 「表示」>「パネル」のサブメニューの中身。 パネルごとにチェック付きの項目を並べ、押された項目のパネルを隠す・出す。
pub fn view_menu_items(ui: &mut egui::Ui, toggles: &mut [&mut PanelToggle]) {
    for toggle in toggles {
        if menu_items::check_item(ui, toggle.label, true, toggle.visible) {
            toggle.visible = !toggle.visible;
        }
    }
}

/// 幅を変えるパネルの境界 (つかむ場所) の太さ (px)。
pub const HANDLE_WIDTH: f32 = 6.0;

/// 幅を変えるパネルの、境界のあるがわ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// パネルの右端が境界 (左のパネル)。 右へ動かすと広がる。
    Right,
    /// パネルの左端が境界 (右のパネル)。 左へ動かすと広がる。
    Left,
}

/// 境界をつかむ場所。 パネルの内側に置く。
pub fn handle_rect(panel: Rect, edge: Edge) -> Rect {
    match edge {
        Edge::Right => Rect::from_min_max(
            Pos2::new(panel.right() - HANDLE_WIDTH, panel.top()),
            panel.right_bottom(),
        ),
        Edge::Left => Rect::from_min_max(
            panel.left_top(),
            Pos2::new(panel.left() + HANDLE_WIDTH, panel.bottom()),
        ),
    }
}

/// 境界 `handle` の上の位置か。 境界を押したかどうかの当たり判定。
pub fn handle_contains(handle: Option<Rect>, pos: Pos2) -> bool {
    handle.is_some_and(|handle| handle.contains(pos))
}

/// 位置 `pos` の一番上の層が、画面の土台 (ほかのウィンドウやメニューが重なっていない) か。
pub fn is_base_layer_at(ctx: &Context, pos: Pos2) -> bool {
    ctx.layer_id_at(pos)
        .is_none_or(|layer| layer.order == Order::Background)
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    start_width: f32,
    start_x: f32,
}

/// 境界のドラッグで `min` 以上 `max` 以下に変えられるパネルの幅。
///
/// 押す・動かす・離すのイベントを 1 つずつ順に渡す。 1 フレームにまとまったイベントでも、
/// 押した位置 (起点) は押したイベントの位置になる。
pub struct ResizableWidth {
    width: f32,
    min: f32,
    max: f32,
    edge: Edge,
    drag: Option<Drag>,
}

impl ResizableWidth {
    /// 既定の幅 `default`、下限 `min`、上限 `max` (px) の `ResizableWidth`。
    pub fn new(edge: Edge, default: f32, min: f32, max: f32) -> Self {
        Self {
            width: default.clamp(min, max),
            min,
            max,
            edge,
            drag: None,
        }
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    /// 幅を `width` (下限と上限の範囲に収める) にし、途中のドラッグをやめる。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "ウィンドウの配置の記憶 (#340) が復元に使う")
    )]
    pub fn set_width(&mut self, width: f32) {
        self.width = width.clamp(self.min, self.max);
        self.drag = None;
    }

    /// 境界 `handle` の上で押したら、押した位置と幅を起点にしてドラッグを始める。
    pub fn press(&mut self, handle: Option<Rect>, pos: Pos2) {
        if self.drag.is_none() && handle_contains(handle, pos) {
            self.drag = Some(Drag {
                start_width: self.width,
                start_x: pos.x,
            });
        }
    }

    /// ドラッグ中なら、起点の幅に移動量を足して幅を変える。
    pub fn move_to(&mut self, pos: Pos2) {
        if let Some(drag) = self.drag {
            let moved = pos.x - drag.start_x;
            let signed = match self.edge {
                Edge::Right => moved,
                Edge::Left => -moved,
            };
            self.width = (drag.start_width + signed).clamp(self.min, self.max);
        }
    }

    /// ドラッグを終える。
    pub fn release(&mut self) {
        self.drag = None;
    }

    /// 境界の上にいる間とドラッグ中は、左右に動かせるカーソルにする。
    pub fn show_cursor(&self, ctx: &Context, handle: Option<Rect>, pos: Option<Pos2>) {
        let hovering = handle.zip(pos).is_some_and(|(h, p)| h.contains(p));
        if self.drag.is_some() || hovering {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }
}

/// パネルの境界のドラッグが触るもの。 幅と、境界をつかむ場所 (前のフレームで置いたもの)。
pub struct PanelBorderEnv<'a> {
    pub width: &'a mut ResizableWidth,
    pub handle: Option<Rect>,
}

/// パネルの境界を押して幅を変える操作。 クリックとドラッグを分ける閾値を持たず (0)、少しでも動けば
/// ドラッグとして、押した位置を起点に幅を変える。 トランザクションは使わない (幅はドキュメントに入れない)。
pub struct PanelBorderTool;

impl EditTool for PanelBorderTool {
    type Env<'a> = PanelBorderEnv<'a>;

    fn threshold(&self) -> f64 {
        0.0
    }

    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        (f64::from(now.x) - f64::from(press.x)).abs()
    }

    fn uses_transaction(&self) -> bool {
        false
    }

    fn on_press(&mut self, _session: &mut Session, env: &mut PanelBorderEnv<'_>, press: Pos2) {
        env.width.press(env.handle, press);
    }

    fn on_drag(
        &mut self,
        _session: &mut Session,
        env: &mut PanelBorderEnv<'_>,
        _press: Pos2,
        now: Pos2,
    ) {
        env.width.move_to(now);
    }

    /// 動かさずに離した。 幅は変えない。
    fn on_click(&mut self, _session: &mut Session, env: &mut PanelBorderEnv<'_>, _press: Pos2) {
        env.width.release();
    }

    fn on_drag_end(
        &mut self,
        _session: &mut Session,
        env: &mut PanelBorderEnv<'_>,
        _press: Pos2,
        _release: Pos2,
    ) {
        env.width.release();
    }

    /// 取り消した。 幅はその時点のまま、ドラッグを終える。
    fn on_cancel(
        &mut self,
        _session: &mut Session,
        env: &mut PanelBorderEnv<'_>,
        _was: ToolState,
        _kind: CancelKind,
    ) {
        env.width.release();
    }
}
