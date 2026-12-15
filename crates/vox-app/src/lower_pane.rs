//! 下段 (「ボーカル編集」「ミキサー」のタブ)。 下段の高さの規則と、上段との境界のドラッグ、タブの見出しの行を持つ。
//!
//! 下段の高さ (タブの見出しを含む) は UI 状態で、履歴にもプロジェクトにも入れない。 タブの見出しの行
//! (`show_tab_row`) は、右ペインの「ガイド」「詳細」の切り替えも使う。

use eframe::egui::{self, Align, Layout, Pos2, Rect, RichText, UiBuilder};
use vox_core::Session;

use crate::edit_tool::{CancelKind, EditTool, ToolState};
use crate::panels;
use crate::theme;

/// 上段と下段それぞれが残す高さ (px)。
pub const MIN_PANE_HEIGHT: f32 = 120.0;

/// 下段の高さが決まっていないときの、左の列の高さに対する下段の高さの割合の分子 (分母は 10。 上段 4 : 下段 6)。
/// `0.6` を掛けると f32 の丸めで 705 px が 423.00003 px になるため、6 を掛けて 10 で割る (6 の掛け算は実用の高さで
/// 厳密で、割り算は 1 回だけなので、705 → 423、800 → 480 が厳密に出る)。
pub const LOWER_PANE_DEFAULT_TENTHS: f32 = 6.0;

/// 上段との境界をつかむ場所の高さ (px)。 下段の上端の内側に置く。
pub const HANDLE_HEIGHT: f32 = panels::HANDLE_WIDTH;

/// タブの見出しの行の高さ (px)。
pub const TAB_ROW_HEIGHT: f32 = 28.0;

/// 選んでいるタブの下端に引く強調の線の太さ (px)。
const ACCENT_LINE_HEIGHT: f32 = 2.0;
/// 見出しの行の下端の境界線の太さ (px)。
const BORDER_LINE_HEIGHT: f32 = 1.0;

/// 下段のタブ。 起動時は「ボーカル編集」。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LowerTab {
    #[default]
    VocalEditor,
    MixerTab,
}

impl LowerTab {
    /// 見出しの文言。
    pub fn label(self) -> &'static str {
        match self {
            Self::VocalEditor => "ボーカル編集",
            Self::MixerTab => "ミキサー",
        }
    }
}

/// 下段の高さ (タブの見出しを含む)。 決まるまでは左の列の高さの 6/10 (`LOWER_PANE_DEFAULT_TENTHS`) で、境界のドラッグで決まる。
#[derive(Debug, Default)]
pub struct LowerPaneHeight {
    /// 決まった高さ (px)。 未決定なら `None`。
    px: Option<f32>,
    /// 境界を押している (まだクリックかドラッグか決まらない間とドラッグの最中)。
    pressing: bool,
}

impl LowerPaneHeight {
    pub fn new() -> Self {
        Self::default()
    }

    /// 左の列の高さが `column_height` のときの下段の高さ。 未決定なら、列の高さの 6/10 (`LOWER_PANE_DEFAULT_TENTHS`) で決めてから、
    /// 決まっている値と同じ規則で切り詰める。 上段と下段がそれぞれ `MIN_PANE_HEIGHT` 以上残るように切り詰め、切り詰めた値を保つ。
    /// 列が `MIN_PANE_HEIGHT` の 2 倍に満たないときは半分ずつにし、保っている値は `MIN_PANE_HEIGHT` に切り詰める
    /// (列がどれだけ狭くなっても、広がったときの高さが 240 px 以上の列のときと同じになるように)。
    /// 列が小さい間は、まだ決まっていなければ決めない。
    pub fn resolve(&mut self, column_height: f32) -> f32 {
        if column_height < MIN_PANE_HEIGHT * 2.0 {
            if self.px.is_some() {
                self.px = Some(MIN_PANE_HEIGHT);
            }
            return column_height / 2.0;
        }
        let height = self
            .px
            .unwrap_or(column_height * LOWER_PANE_DEFAULT_TENTHS / 10.0)
            .clamp(MIN_PANE_HEIGHT, column_height - MIN_PANE_HEIGHT);
        self.px = Some(height);
        height
    }

    /// 境界のドラッグで下段の高さを `height` にする (`resolve` と同じ規則で切り詰める)。
    /// 列が `MIN_PANE_HEIGHT` の 2 倍に満たないときは半分ずつで動かせないため、何もしない。
    pub fn set_dragged(&mut self, height: f32, column_height: f32) {
        if column_height < MIN_PANE_HEIGHT * 2.0 {
            return;
        }
        self.px = Some(height.clamp(MIN_PANE_HEIGHT, column_height - MIN_PANE_HEIGHT));
    }

    /// 境界の上にいる間と押している間は、上下に動かせるカーソルにする。
    pub fn show_cursor(&self, ctx: &egui::Context, handle: Option<Rect>, pos: Option<Pos2>) {
        let hovering = handle.zip(pos).is_some_and(|(h, p)| h.contains(p));
        if self.pressing || hovering {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
    }
}

/// 下段の上端の、境界をつかむ場所。
pub fn handle_rect(lower: Rect) -> Rect {
    Rect::from_min_max(
        lower.left_top(),
        Pos2::new(
            lower.right(),
            (lower.top() + HANDLE_HEIGHT).min(lower.bottom()),
        ),
    )
}

/// 上段との境界のドラッグが触るもの。
pub struct LowerBorderEnv<'a> {
    pub height: &'a mut LowerPaneHeight,
    /// 左の列の高さ (上段と下段の高さの和。 前のフレームで置いたもの)。
    pub column_height: f32,
}

/// 上段と下段の境界を押して下段の高さを変える操作。 クリックとドラッグを垂直の距離 4 px で分ける。
/// トランザクションは使わない (高さはドキュメントに入れない)。
#[derive(Default)]
pub struct LowerBorderTool {
    /// 押した時点の下段の高さ。
    start_height: f32,
}

impl EditTool for LowerBorderTool {
    type Env<'a> = LowerBorderEnv<'a>;

    fn threshold(&self) -> f64 {
        4.0
    }

    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        (f64::from(now.y) - f64::from(press.y)).abs()
    }

    fn uses_transaction(&self) -> bool {
        false
    }

    fn on_press(&mut self, _session: &mut Session, env: &mut LowerBorderEnv<'_>, _press: Pos2) {
        self.start_height = env.height.resolve(env.column_height);
        env.height.pressing = true;
    }

    /// 起点の高さに、上へ動かした量を足す。
    fn on_drag(
        &mut self,
        _session: &mut Session,
        env: &mut LowerBorderEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        let moved_up = press.y - now.y;
        env.height
            .set_dragged(self.start_height + moved_up, env.column_height);
    }

    /// 動かさずに離した。 高さは変えない。
    fn on_click(&mut self, _session: &mut Session, env: &mut LowerBorderEnv<'_>, _press: Pos2) {
        env.height.pressing = false;
    }

    fn on_drag_end(
        &mut self,
        _session: &mut Session,
        env: &mut LowerBorderEnv<'_>,
        _press: Pos2,
        _release: Pos2,
    ) {
        env.height.pressing = false;
    }

    /// 取り消した。 高さはその時点のまま、ドラッグを終える。
    fn on_cancel(
        &mut self,
        _session: &mut Session,
        env: &mut LowerBorderEnv<'_>,
        _was: ToolState,
        _kind: CancelKind,
    ) {
        env.height.pressing = false;
    }
}

/// 下段の領域を、タブの見出しの行と中身に分けた領域。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LowerRects {
    pub tabs: Rect,
    /// 見出しのボタンを置く範囲。 見出しの行のうち、境界をつかむ場所 (上端の `HANDLE_HEIGHT`) より下。
    pub tab_buttons: Rect,
    /// 見出しの行のうち、境界をつかむ場所 (上端の `HANDLE_HEIGHT`)。
    pub tab_border: Rect,
    pub content: Rect,
}

impl LowerRects {
    pub fn new(lower: Rect) -> Self {
        let tabs_bottom = (lower.top() + TAB_ROW_HEIGHT).min(lower.bottom());
        let tabs = Rect::from_min_max(lower.min, Pos2::new(lower.right(), tabs_bottom));
        let buttons_top = handle_rect(lower).bottom().min(tabs_bottom);
        Self {
            tabs,
            tab_buttons: Rect::from_min_max(
                Pos2::new(tabs.left(), buttons_top),
                tabs.right_bottom(),
            ),
            tab_border: Rect::from_min_max(tabs.min, Pos2::new(tabs.right(), buttons_top)),
            content: Rect::from_min_max(Pos2::new(lower.left(), tabs_bottom), lower.max),
        }
    }
}

/// `rect` にタブの見出しの行を描く。 `tabs` の見出しを `buttons` の中に左から並べ、押した見出しを `current` にする。
/// `buttons` は `rect` の内側で、行の境界をつかむ場所 (下段は上端の 6 px、右ペインは左端の 6 px) を除いた範囲。
/// 見出しのボタンが境界をつかむ場所に重ならないようにする。 `border` はその境界をつかむ場所 (`rect` の内側)。
/// `border` の上で押した操作は、離した位置にかかわらず境界のものとして、見出しを押したことにしない
/// (egui は、ボタンの近く (`interact_radius`) の押下をボタンのものとして扱うため、`border` に見出しより先に
/// 押下を受ける部品を置く)。 `id_salt` は行ごとに変えない固定の名前 (境界のドラッグで行が動いても、押している部品が変わらない)。
/// 選んでいる見出しは文字を `theme::TEXT`、ほかは `theme::WEAK_TEXT` にし、選んでいる見出しの下端に
/// `theme::ACCENT` の線を引く。 行の背景は `theme::PANEL_BACKGROUND`、下端に `theme::BORDER` の線を引く。
pub fn show_tab_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    rect: Rect,
    buttons: Rect,
    border: Rect,
    tabs: &[(T, &str)],
    current: &mut T,
) {
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, theme::PANEL_BACKGROUND);
    // 行の下端から `height` の高さの帯
    let bottom_band = |height: f32| {
        Rect::from_min_max(
            Pos2::new(rect.left(), (rect.bottom() - height).max(rect.top())),
            rect.right_bottom(),
        )
    };
    painter.rect_filled(bottom_band(BORDER_LINE_HEIGHT), 0.0, theme::BORDER);

    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(buttons)
            .layout(Layout::left_to_right(Align::Center)),
    );
    // 境界をつかむ場所の上の押下を受ける部品。 見出しのボタンより先に置く (egui は、ボタンの近くの押下もボタンの
    // ものとして扱うが、部品の範囲の中の押下は、その部品のものにする)
    ui.interact(
        border,
        egui::Id::unique(("tab_row_border", id_salt)),
        egui::Sense::drag(),
    );
    let mut selected_rect = None;
    for (tab, label) in tabs {
        let selected = *tab == *current;
        let color = if selected {
            theme::TEXT
        } else {
            theme::WEAK_TEXT
        };
        let button = egui::Button::selectable(selected, RichText::new(*label).color(color))
            .min_size(egui::vec2(0.0, buttons.height()));
        let response = child.add(button);
        if selected {
            selected_rect = Some(response.rect);
        }
        if response.clicked() {
            *current = *tab;
        }
    }
    // 選んでいる見出しの下端の線 (押した直後の見出しの線は、次のフレームから)
    if let Some(selected_rect) = selected_rect {
        let band = bottom_band(ACCENT_LINE_HEIGHT);
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(selected_rect.left(), band.top()),
                Pos2::new(selected_rect.right(), band.bottom()),
            ),
            0.0,
            theme::ACCENT,
        );
    }
}

/// 下段の中身に背景だけを描く。 「ボーカル編集」は、トラック一覧と同じ幅の左の列 (`PANEL_BACKGROUND`) と、
/// タイムラインと同じ x の範囲の右の領域 (音符の領域と、声の大きさのグラフの欄を合わせたもの。 `LANE_BACKGROUND`) に分ける。
pub fn paint_content(ui: &egui::Ui, content: Rect, vocal_editor_region: Option<Rect>) {
    let painter = ui.painter();
    painter.rect_filled(content, 0.0, theme::PANEL_BACKGROUND);
    if let Some(region) = vocal_editor_region {
        painter.rect_filled(region, 0.0, theme::LANE_BACKGROUND);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_six_tenths_of_the_column() {
        let mut height = LowerPaneHeight::new();
        assert_eq!(height.resolve(1000.0), 600.0);
    }

    #[test]
    fn default_keeps_the_upper_pane_at_120_on_both_sides() {
        // 列 300 px: 0.6 倍 = 180、上段はちょうど 120 px
        assert_eq!(LowerPaneHeight::new().resolve(300.0), 180.0);
        // 列 299 px: 0.6 倍 = 179.4 だと上段が 119.6 px になるため、上段 120 px を残して 179 px
        assert_eq!(LowerPaneHeight::new().resolve(299.0), 179.0);
        // 列 301 px: 0.6 倍 = 180.6、上段は 120.4 px
        assert_eq!(LowerPaneHeight::new().resolve(301.0), 180.6);
        // 列 240 px: 0.6 倍 = 144 だと上段が 96 px になるため、半分ずつと同じ 120 px
        assert_eq!(LowerPaneHeight::new().resolve(240.0), 120.0);
        // 列 241 px: 上段 120 px を残して 121 px
        assert_eq!(LowerPaneHeight::new().resolve(241.0), 121.0);
    }

    #[test]
    fn dragged_height_does_not_return_to_six_tenths() {
        let mut height = LowerPaneHeight::new();
        height.set_dragged(400.0, 1000.0);
        assert_eq!(height.resolve(1000.0), 400.0);
        // 列が広がっても、0.6 倍 (1200) には戻らない
        assert_eq!(height.resolve(2000.0), 400.0);
    }

    #[test]
    fn small_column_splits_in_half() {
        // 列が 240 px 未満のときは半分ずつ。 240 px ちょうどは、どちらも 120 px
        assert_eq!(LowerPaneHeight::new().resolve(239.0), 119.5);
        assert_eq!(LowerPaneHeight::new().resolve(240.0), 120.0);
        assert_eq!(LowerPaneHeight::new().resolve(100.0), 50.0);
    }

    #[test]
    fn drag_is_clamped_to_120_on_both_sides() {
        // 列 600 px: 下段は 120 px 以上 480 px 以下 (上段が 120 px 以上残る)
        let cases: [(f32, f32); 6] = [
            (121.0, 121.0),
            (120.0, 120.0),
            (119.0, 120.0),
            (479.0, 479.0),
            (480.0, 480.0),
            (481.0, 480.0),
        ];
        for (dragged, expected) in cases {
            let mut height = LowerPaneHeight::new();
            height.set_dragged(dragged, 600.0);
            assert_eq!(height.resolve(600.0), expected, "{dragged} px にドラッグ");
        }
    }

    #[test]
    fn resize_keeps_px_and_reclamps() {
        let mut height = LowerPaneHeight::new();
        height.set_dragged(300.0, 600.0);
        assert_eq!(height.resolve(600.0), 300.0);
        // 列が広がっても px を保つ
        assert_eq!(height.resolve(800.0), 300.0);
        // 列が狭くなったら上段 120 px を残す
        assert_eq!(height.resolve(400.0), 280.0);
        // 切り詰めた値を保つ (広がっても 300 には戻らない)
        assert_eq!(height.resolve(800.0), 280.0);
    }

    #[test]
    fn small_column_clamps_the_kept_value_too() {
        // 列が 240 px 未満のときも、保っている値を切り詰める (400 px のときと同じく、広がっても元には戻らない)
        for (small, expected) in [(239.0, 120.0), (240.0, 120.0), (200.0, 120.0)] {
            let mut height = LowerPaneHeight::new();
            height.set_dragged(300.0, 800.0);
            assert_eq!(height.resolve(small), small / 2.0, "{small} px の列");
            assert_eq!(
                height.resolve(800.0),
                expected,
                "{small} px の列のあとに 800 px へ広げる"
            );
        }
    }

    #[test]
    fn small_column_keeps_an_undecided_height_undecided() {
        // まだ決まっていなければ、小さい列を通っても、広がったときの既定は列の 0.6 倍
        let mut height = LowerPaneHeight::new();
        assert_eq!(height.resolve(200.0), 100.0);
        assert_eq!(height.resolve(800.0), 480.0);
    }
}
