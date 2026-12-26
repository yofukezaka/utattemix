//! 下段 (「ボーカル編集」「ミキサー」のタブ)。 上段と下段の高さの規則と、上段との境界のドラッグ、タブの見出しの行を持つ。
//!
//! 上段の元の高さ (下段の高さはその残り) は UI 状態で、履歴にもプロジェクトにも入れない。 タブの見出しの行
//! (`show_tab_row`) は、右ペインの「ガイド」「詳細」の切り替えも使う。

use eframe::egui::{self, Align, Layout, Pos2, Rect, RichText, UiBuilder};
use vox_core::Session;

use crate::edit_tool::{CancelKind, EditTool, ToolState};
use crate::panels;
use crate::theme;

/// 上段と下段それぞれが残す高さ (px)。
pub const MIN_PANE_HEIGHT: f32 = 120.0;

/// 上段の元の高さが決まっていないときの、左の列の高さに対する下段の高さの割合の分子 (分母は 10。 上段 4 : 下段 6)。
/// `0.6` を掛けると f32 の丸めで 705 px が 423.00003 px になるため、6 を掛けて 10 で割る (6 の掛け算は実用の高さで
/// 厳密で、割り算は 1 回だけなので、705 → 423、800 → 480 が厳密に出る)。
pub const LOWER_PANE_DEFAULT_TENTHS: f32 = 6.0;

/// 上段との境界をつかむ場所の高さ (px)。 下段の上端の内側に置く。
pub const HANDLE_HEIGHT: f32 = panels::HANDLE_WIDTH;

/// タブの見出しの部品の高さ (px)。 右ペインでは、切り替えの行の高さでもある。
pub const TAB_HEADING_HEIGHT: f32 = 28.0;
/// 下段のタブの見出しの行の高さ (px)。 上端の境界をつかむ場所と、その下の見出しを、重ねずに縦に並べる。
const LOWER_TAB_ROW_HEIGHT: f32 = HANDLE_HEIGHT + TAB_HEADING_HEIGHT;

/// 選んでいるタブの下端に引く強調の線の太さ (px)。
const ACCENT_LINE_HEIGHT: f32 = 2.0;
/// 見出しの行の下端の境界線の太さ (px)。
const BORDER_LINE_HEIGHT: f32 = 1.0;
/// 見出しの左右の余白と、角 (px)。
const HEADING_PADDING: f32 = 8.0;
const HEADING_CORNER_RADIUS: u8 = 6;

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

/// 上段の元の高さ。 決まるまでは `None` で、最初に 240 px 以上の列で描くときに列の 4 割 (下段が
/// `LOWER_PANE_DEFAULT_TENTHS`) で決め、境界のドラッグで置き換える。 画面の上段の高さは、この値と列の高さから毎回求め、
/// 列の高さが変わっても元の高さは書き換えない (ウィンドウの高さの変化は下段が受ける)。
#[derive(Debug, Default)]
pub struct UpperPaneHeight {
    /// 元の高さ (px)。 `MIN_PANE_HEIGHT` 以上。 未決定なら `None`。
    preferred: Option<f32>,
    /// 境界を押している (まだクリックかドラッグか決まらない間とドラッグの最中)。
    pressing: bool,
}

impl UpperPaneHeight {
    pub fn new() -> Self {
        Self::default()
    }

    /// 左の列の高さが `column_height` のときの画面の上段の高さ (`shown`)。 元の高さがまだなく、列が `MIN_PANE_HEIGHT` の
    /// 2 倍以上なら、先に下段を列の 6/10、上段をその残り (`MIN_PANE_HEIGHT` 以上) として決める。 決まっている値は書き換えない。
    pub fn resolve(&mut self, column_height: f32) -> f32 {
        if self.preferred.is_none() && column_height >= MIN_PANE_HEIGHT * 2.0 {
            self.preferred = Some(default_upper_height(column_height));
        }
        // 上の処理の後は、どの列の高さでも値がある
        self.shown(column_height).unwrap_or_default()
    }

    /// 左の列の高さが `column_height` のときに画面に出る上段の高さ。 `resolve` と違い、何も書き換えない。 元の高さが
    /// まだなければ、その列で描くときに決まるはずの値 (4:6。 列が `MIN_PANE_HEIGHT` の 2 倍に満たなければ半分) を返す。
    pub fn planned(&self, column_height: f32) -> f32 {
        self.shown(column_height)
            .unwrap_or_else(|| default_upper_height(column_height))
    }

    /// 左の列の高さが `column_height` のときの画面の上段の高さ。 何も書き換えない。 列が `MIN_PANE_HEIGHT` の 2 倍に
    /// 満たないときは半分。 そうでなければ、元の高さを下段が `MIN_PANE_HEIGHT` 以上残るように切り詰めた値で、
    /// 元の高さがまだなければ `None`。
    pub fn shown(&self, column_height: f32) -> Option<f32> {
        if column_height < MIN_PANE_HEIGHT * 2.0 {
            return Some(column_height / 2.0);
        }
        self.preferred
            .map(|height| height.min(column_height - MIN_PANE_HEIGHT))
    }

    /// 境界のドラッグで上段の高さを `height` にする。 上段も下段も `MIN_PANE_HEIGHT` 以上になるように切り詰めて、
    /// 元の高さにする。 列が `MIN_PANE_HEIGHT` の 2 倍に満たないときは半分ずつで動かせないため、何もしない。
    pub fn set_dragged(&mut self, height: f32, column_height: f32) {
        if column_height < MIN_PANE_HEIGHT * 2.0 {
            return;
        }
        self.preferred = Some(height.clamp(MIN_PANE_HEIGHT, column_height - MIN_PANE_HEIGHT));
    }

    /// 上段の元の高さ。 画面で縮んでいるときも元の値を返す。 まだ決まっていなければ `None`。
    pub fn preferred(&self) -> Option<f32> {
        self.preferred
    }

    /// 上段の元の高さを与える。 与えた後は 4:6 で決めない。 `MIN_PANE_HEIGHT` 未満はその値にする。 上限は切り詰めず、
    /// 表示のときに縮める。
    pub fn set_preferred(&mut self, height: f32) {
        self.preferred = Some(height.max(MIN_PANE_HEIGHT));
    }

    /// 境界の上にいる間と押している間は、上下に動かせるカーソルにする。
    pub fn show_cursor(&self, ctx: &egui::Context, handle: Option<Rect>, pos: Option<Pos2>) {
        let hovering = handle.zip(pos).is_some_and(|(h, p)| h.contains(p));
        if self.pressing || hovering {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
    }
}

/// 元の高さを 4:6 で決めるときの上段の高さ。 下段を列の 6/10、上段をその残り (`MIN_PANE_HEIGHT` 以上) とする。
fn default_upper_height(column_height: f32) -> f32 {
    let lower = column_height * LOWER_PANE_DEFAULT_TENTHS / 10.0;
    (column_height - lower).max(MIN_PANE_HEIGHT)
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
    pub height: &'a mut UpperPaneHeight,
    /// 左の列の高さ (上段と下段の高さの和。 前のフレームで置いたもの)。
    pub column_height: f32,
}

/// 上段と下段の境界を押して上段と下段の高さを変える操作。 クリックとドラッグを垂直の距離 4 px で分ける。
/// トランザクションは使わない (高さはドキュメントに入れない)。
#[derive(Default)]
pub struct LowerBorderTool {
    /// 押した時点の画面の上段の高さ。
    start_height: Option<f32>,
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
        // 画面に出ている高さを起点にする。 押しただけでは元の高さを変えない。 列が小さい間に押した操作は起点を
        // 持たず、押したまま列が広がっても元の高さを変えない
        self.start_height = env
            .height
            .shown(env.column_height)
            .filter(|_| env.column_height >= MIN_PANE_HEIGHT * 2.0);
        env.height.pressing = true;
    }

    /// 起点の上段の高さに、下へ動かした量を足す。
    fn on_drag(
        &mut self,
        _session: &mut Session,
        env: &mut LowerBorderEnv<'_>,
        press: Pos2,
        now: Pos2,
    ) {
        let moved_down = now.y - press.y;
        if let Some(start_height) = self.start_height {
            env.height
                .set_dragged(start_height + moved_down, env.column_height);
        }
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
    pub content: Rect,
    /// 中身のうち、欄 (`graph`) より上。 「ボーカル編集」では音符の領域の縦の範囲。
    pub notes: Rect,
    /// 中身の下端の、声の大きさのグラフの欄の縦の範囲。
    pub graph: Rect,
}

impl LowerRects {
    /// 下段の領域 `lower` を分ける。 `graph_height` は声の大きさのグラフの欄の高さ (出さなければ 0)。 中身が欄より
    /// 低いときは、中身全体が欄で、`notes` の高さは 0。 `notes` と `graph` の幅は `content` と同じ。
    pub fn new(lower: Rect, graph_height: f32) -> Self {
        let tabs_bottom = (lower.top() + LOWER_TAB_ROW_HEIGHT).min(lower.bottom());
        let tabs = Rect::from_min_max(lower.min, Pos2::new(lower.right(), tabs_bottom));
        let buttons_top = handle_rect(lower).bottom().min(tabs_bottom);
        let content = Rect::from_min_max(Pos2::new(lower.left(), tabs_bottom), lower.max);
        let split_y = content.bottom() - graph_height.min(content.height().max(0.0));
        Self {
            tabs,
            tab_buttons: Rect::from_min_max(
                Pos2::new(tabs.left(), buttons_top),
                tabs.right_bottom(),
            ),
            content,
            notes: Rect::from_min_max(content.min, Pos2::new(content.right(), split_y)),
            graph: Rect::from_min_max(Pos2::new(content.left(), split_y), content.max),
        }
    }
}

/// `rect` にタブの見出しの行を描く。 `tabs` の見出しを `buttons` の中に左から並べ、押した見出しを `current` にする。
/// `buttons` は `rect` の内側で、行の境界をつかむ場所 (下段は上端の 6 px、右ペインは左端の 6 px) を除いた範囲。
/// 見出しのボタンが境界をつかむ場所に重ならないようにする (境界の上の押下は `border_press` が受け止める)。
/// 選んでいる見出しは文字を `theme::TEXT`、ほかは `theme::WEAK_TEXT` にし、選んでいる見出しの下端に
/// `theme::ACCENT` の線を引く。 行の背景は `theme::PANEL_BACKGROUND`、下端に `theme::BORDER` の線を引く。
pub fn show_tab_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    rect: Rect,
    buttons: Rect,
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
    heading_style(child.style_mut());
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

/// 見出しの部品の Style。 ボタンに共通の余白、高さ、角、枠線は使わない。 高さは `buttons` の高さで、上下の余白は 0 にする
/// (文字の大きさに左右されない)。
fn heading_style(style: &mut egui::Style) {
    style.spacing.button_padding = egui::vec2(HEADING_PADDING, 0.0);
    style.spacing.interact_size.y = 0.0;
    theme::set_corner_radius(style, HEADING_CORNER_RADIUS);
    let widgets = &mut style.visuals.widgets;
    widgets.hovered.bg_stroke = egui::Stroke::new(1.0, theme::HOVERED_OUTLINE);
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

    /// 元の高さに `preferred` を与えた値。
    fn given(preferred: f32) -> UpperPaneHeight {
        let mut height = UpperPaneHeight::new();
        height.set_preferred(preferred);
        height
    }

    // ---- H1: 4:6 で決める ----

    #[test]
    fn h1_default_is_four_tenths() {
        for (column, expected) in [(1000.0, 400.0), (705.0, 282.0), (800.0, 320.0)] {
            assert_eq!(
                UpperPaneHeight::new().resolve(column),
                expected,
                "列 {column} px"
            );
        }
    }

    #[test]
    fn h1_default_keeps_the_upper_pane_at_120() {
        // 4 割が 120 px を下回る列 (240 以上 300 px 未満) では 120 px
        for column in [240.0, 299.0, 300.0] {
            assert_eq!(
                UpperPaneHeight::new().resolve(column),
                120.0,
                "列 {column} px"
            );
        }
        let upper = UpperPaneHeight::new().resolve(301.0);
        assert!((upper - 120.4).abs() < 1e-3, "列 301 px: {upper}");
    }

    #[test]
    fn h1_the_default_is_decided_once() {
        let mut height = UpperPaneHeight::new();
        assert_eq!(height.resolve(1000.0), 400.0);
        assert_eq!(height.resolve(2000.0), 400.0);
        assert_eq!(height.preferred(), Some(400.0));
    }

    // ---- H2: 240 px 未満の列では決めない ----

    #[test]
    fn h2_a_small_column_does_not_decide() {
        let mut height = UpperPaneHeight::new();
        assert_eq!(height.resolve(239.0), 119.5);
        assert_eq!(height.preferred(), None);
        assert_eq!(height.resolve(240.0), 120.0);
        assert_eq!(height.preferred(), Some(120.0));

        let mut height = UpperPaneHeight::new();
        assert_eq!(height.resolve(200.0), 100.0);
        assert_eq!(height.preferred(), None);
        assert_eq!(height.resolve(800.0), 320.0);
    }

    #[test]
    fn h2_shown_does_not_decide_or_rewrite() {
        let height = UpperPaneHeight::new();
        assert_eq!(height.shown(239.0), Some(119.5));
        assert_eq!(height.shown(240.0), None);
        assert_eq!(height.preferred(), None);

        let height = given(300.0);
        assert_eq!(height.shown(400.0), Some(280.0));
        assert_eq!(height.shown(800.0), Some(300.0));
        assert_eq!(height.preferred(), Some(300.0));
    }

    // ---- H3〜H5: 列の高さの変化 ----

    #[test]
    fn h3_only_the_lower_pane_changes() {
        let mut height = given(300.0);
        // 421 px では下段が 121 px、420 px では下段がちょうど 120 px
        for column in [800.0, 600.0, 421.0, 420.0] {
            assert_eq!(height.resolve(column), 300.0, "列 {column} px");
        }
    }

    #[test]
    fn h4_the_upper_pane_shrinks_and_returns() {
        let mut height = given(300.0);
        for _ in 0..3 {
            for (column, expected) in [
                (419.0, 299.0),
                (400.0, 280.0),
                (300.0, 180.0),
                (420.0, 300.0),
                (800.0, 300.0),
            ] {
                assert_eq!(height.resolve(column), expected, "列 {column} px");
                assert_eq!(height.preferred(), Some(300.0), "列 {column} px");
            }
        }
    }

    #[test]
    fn h5_a_small_column_keeps_the_preferred_height() {
        let mut height = given(300.0);
        assert_eq!(height.resolve(239.0), 119.5);
        height.set_dragged(50.0, 239.0);
        assert_eq!(height.preferred(), Some(300.0));
        assert_eq!(height.resolve(240.0), 120.0);
        assert_eq!(height.resolve(800.0), 300.0);
        // 240 px の列ではドラッグできる
        height.set_dragged(50.0, 240.0);
        assert_eq!(height.preferred(), Some(120.0));
    }

    // ---- H6: 境界のドラッグの切り詰め ----

    #[test]
    fn h6_drag_is_clamped_to_120_on_both_sides() {
        // 列 600 px: 上段は 120 px 以上 480 px 以下 (下段が 120 px 以上残る)
        let cases: [(f32, f32); 6] = [
            (119.0, 120.0),
            (120.0, 120.0),
            (121.0, 121.0),
            (479.0, 479.0),
            (480.0, 480.0),
            (481.0, 480.0),
        ];
        for (dragged, expected) in cases {
            let mut height = UpperPaneHeight::new();
            height.set_dragged(dragged, 600.0);
            assert_eq!(height.resolve(600.0), expected, "{dragged} px にドラッグ");
            assert_eq!(
                height.preferred(),
                Some(expected),
                "{dragged} px にドラッグ"
            );
        }
    }

    // ---- #347: 1 行のときの列の高さでの上段と、下段の分け方 ----

    #[test]
    fn planned_uses_the_undecided_default_without_deciding() {
        let height = UpperPaneHeight::new();
        for (column, expected) in [(1000.0, 400.0), (240.0, 120.0), (239.0, 119.5), (0.0, 0.0)] {
            assert_eq!(height.planned(column), expected, "列 {column} px");
            assert_eq!(height.preferred(), None, "列 {column} px");
        }
    }

    #[test]
    fn planned_follows_the_given_height() {
        let height = given(300.0);
        for (column, expected) in [
            (421.0, 300.0),
            (420.0, 300.0),
            (419.0, 299.0),
            (240.0, 120.0),
            (239.0, 119.5),
        ] {
            assert_eq!(height.planned(column), expected, "列 {column} px");
            assert_eq!(height.preferred(), Some(300.0), "列 {column} px");
        }
    }

    #[test]
    fn lower_rects_split_the_content_into_notes_and_graph() {
        let lower =
            |height: f32| Rect::from_min_size(Pos2::new(10.0, 100.0), egui::vec2(500.0, height));
        // (下段の高さ, 欄の高さ, 行, 見出し, 音符の領域, 欄)。 行は 34 px (つかむ場所 6 px + 見出し 28 px)
        for (height, graph_height, row, heading, notes, graph) in [
            (358.5, 57.0, 34.0, 28.0, 267.5, 57.0),
            (358.5, 0.0, 34.0, 28.0, 324.5, 0.0),
            (120.0, 57.0, 34.0, 28.0, 29.0, 57.0),
            (92.0, 57.0, 34.0, 28.0, 1.0, 57.0),
            (91.0, 57.0, 34.0, 28.0, 0.0, 57.0),
            (90.0, 57.0, 34.0, 28.0, 0.0, 56.0),
            (35.0, 57.0, 34.0, 28.0, 0.0, 1.0),
            (34.0, 57.0, 34.0, 28.0, 0.0, 0.0),
            (33.0, 57.0, 33.0, 27.0, 0.0, 0.0),
            (6.0, 57.0, 6.0, 0.0, 0.0, 0.0),
            (0.0, 57.0, 0.0, 0.0, 0.0, 0.0),
        ] {
            let lower = lower(height);
            let rects = LowerRects::new(lower, graph_height);
            let what = format!("下段 {height} px、欄 {graph_height} px");
            assert_eq!(rects.tabs.height(), row, "{what}: 行");
            assert_eq!(rects.tab_buttons.height(), heading, "{what}: 見出し");
            assert_eq!(
                rects.tab_buttons.top(),
                handle_rect(lower).bottom(),
                "{what}: 見出しの上端"
            );
            assert_eq!(rects.notes.height(), notes, "{what}: 音符の領域");
            assert_eq!(rects.graph.height(), graph, "{what}: 欄");
            assert_eq!(rects.notes.top(), rects.content.top(), "{what}");
            assert_eq!(rects.notes.bottom(), rects.graph.top(), "{what}");
            assert_eq!(rects.graph.bottom(), rects.content.bottom(), "{what}");
            assert_eq!(rects.notes.x_range(), rects.content.x_range(), "{what}");
            assert_eq!(rects.graph.x_range(), rects.content.x_range(), "{what}");
        }
    }

    // ---- C1: 与えた元の高さ ----

    #[test]
    fn c1_a_given_height_is_used() {
        for (value, expected) in [(119.0, 120.0), (120.0, 120.0), (121.0, 121.0)] {
            let mut height = given(value);
            assert_eq!(height.preferred(), Some(expected), "{value} px を与える");
            assert_eq!(height.resolve(800.0), expected, "{value} px を与える");
        }
        // 列に入らない大きな値はそのまま持ち、表示のときに縮める
        let mut height = given(5000.0);
        assert_eq!(height.resolve(800.0), 680.0);
        assert_eq!(height.preferred(), Some(5000.0));
        assert_eq!(height.resolve(6000.0), 5000.0);
    }
}
