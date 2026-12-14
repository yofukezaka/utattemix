//! 揺れ・ふらつきの量のスライダー (f054)。 描画 (`show_scale_slider`) と、押す・動かす・離すの操作 (`NoteScaleTool`)。
//!
//! 見た目と値の動きは、インスペクターの音量・パンのスライダー (`inspector::draw_slider`) とそろえる。 値は 0〜200% の
//! 整数で、位置と値は線形に対応する (`percent_at`、`ratio_of_percent`)。 キーボードでは値を変えない
//! (矢印キーはボーカル編集で音高の移動に使う)。 ガイドの ①-4 (f056) からも同じ部品を使う。
//!
//! `NoteScaleTool` は、クリックなら押した位置の値を 1 つのコマンドで、水平に 4 px 以上動かしたドラッグなら
//! 1 つのトランザクションで、押した時点で選んでいた音符すべてに `Command::SetNoteScale` を当てる。 対象の音符と
//! トラックは押した時点で決め、ドラッグの途中で選択が変わっても変えない。

use eframe::egui::{Align, Layout, Pos2, Ui, vec2};
use vox_core::{Command, NoteId, NoteScaleKind, Session, TrackId};

use crate::edit_tool::EditTool;
use crate::inspector::{SLIDER_HEIGHT, SliderLayout, draw_slider, slider_ratio};
use crate::interaction::DRAG_THRESHOLD_PX;

/// スライダーの最大の値 (%)。 vox-core の `NOTE_SCALE_MAX` (2.0) の 100 倍。
const PERCENT_MAX: u32 = 200;
/// 名前の列の幅 (px)。
const NAME_COLUMN_WIDTH: f32 = 64.0;
/// 値の列の幅 (px)。
const VALUE_COLUMN_WIDTH: f32 = 48.0;
/// スライダーの幅の下限 (px)。
const MIN_SLIDER_WIDTH: f32 = 40.0;

/// 描いたスライダーの位置。 入力の当たり判定と、テストが読む値に使う。
pub(crate) type ScaleSliderLayout = SliderLayout;

/// スライダーの x に当たる値 (整数の %、0〜200)。 `x0`〜`x1` の外は端の値。
pub(crate) fn percent_at(x: f32, x0: f32, x1: f32) -> u32 {
    let percent = (slider_ratio(x, x0, x1) * f64::from(PERCENT_MAX)).round();
    // 割合は 0.0〜1.0 に収まっているので、整数にしても 0〜200 に収まる
    (percent as u32).min(PERCENT_MAX)
}

/// 値 `percent` (%) の、スライダー上の割合 (0.0〜1.0)。
pub(crate) fn ratio_of_percent(percent: u32) -> f64 {
    f64::from(percent.min(PERCENT_MAX)) / f64::from(PERCENT_MAX)
}

/// 倍率 `scale` (1.0 が 100%) を、スライダーに出す整数の % にする。 0〜200 に収める。
pub(crate) fn percent_of_scale(scale: f64) -> u32 {
    let percent = (scale * 100.0).round().clamp(0.0, f64::from(PERCENT_MAX));
    // 0〜200 に収めた整数なので、切り捨てる端数はない
    percent as u32
}

/// 画面に出す名前と、読み上げのラベル。 どちらも feature doc の文言。
fn labels(kind: NoteScaleKind) -> (&'static str, &'static str) {
    match kind {
        NoteScaleKind::Modulation => ("揺れ", "揺れ"),
        NoteScaleKind::Drift => ("ふらつき", "ふらつき"),
    }
}

/// 名前・スライダー・値 (`100%` の形) を横に並べた行を描く。 `width` は行の幅で、スライダーの幅は
/// そこから名前の列と値の列を引いた幅 (下限 40 px)。 `enabled` が偽なら無効 (薄く描き、読み上げでも無効)。
/// 描いたスライダーの位置を返す。 押す・動かす・離すは `NoteScaleTool` が扱う。
pub(crate) fn show_scale_slider(
    ui: &mut Ui,
    width: f32,
    kind: NoteScaleKind,
    percent: u32,
    enabled: bool,
) -> ScaleSliderLayout {
    let (name, accessible_label) = labels(kind);
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            let spacing = ui.spacing().item_spacing.x;
            let slider_width = (width - NAME_COLUMN_WIDTH - VALUE_COLUMN_WIDTH - 2.0 * spacing)
                .max(MIN_SLIDER_WIDTH);
            fixed_column(ui, NAME_COLUMN_WIDTH, name);
            let layout = draw_slider(
                ui,
                slider_width,
                ratio_of_percent(percent),
                f64::from(percent),
                accessible_label,
                false,
            );
            fixed_column(ui, VALUE_COLUMN_WIDTH, &format!("{percent}%"));
            layout
        })
        .inner
    })
    .inner
}

/// 幅 `width` の列を 1 つ取り、左寄せで縦中央に `text` を置く。 文字の幅によらず、列の幅は変わらない
/// (名前と値の列がそろい、スライダーの位置が行によらず同じになる)。
fn fixed_column(ui: &mut Ui, width: f32, text: &str) {
    ui.allocate_ui_with_layout(
        vec2(width, SLIDER_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            // 文字が短くても、列の大きさを保つ
            ui.set_min_size(vec2(width, SLIDER_HEIGHT));
            ui.label(text);
        },
    );
}

/// スライダーを押した時点で決まるもの。 `NoteScaleTool` は、押した出来事 (`ToolEvent::Press`) のときだけ読む。
pub(crate) struct NoteScaleEnv<'a> {
    /// 押したスライダーの種類。
    pub kind: NoteScaleKind,
    /// 倍率を変える音符のトラック。
    pub track: TrackId,
    /// 倍率を変える音符 (押した時点で選んでいた音符)。
    pub notes: &'a [NoteId],
    /// スライダーの値が動く範囲の左端と右端の x。
    pub x0: f32,
    pub x1: f32,
}

impl NoteScaleEnv<'static> {
    /// 押す以外の出来事 (動く・離す・取り消し) に渡す、何も持たない env。
    pub(crate) fn idle() -> Self {
        Self {
            kind: NoteScaleKind::Modulation,
            track: TrackId(0),
            notes: &[],
            x0: 0.0,
            x1: 0.0,
        }
    }
}

/// スライダーを押す操作。 押した時点の対象を持ち、ドラッグの間はその対象に値を当て続ける。
pub(crate) struct NoteScaleTool {
    kind: NoteScaleKind,
    track: TrackId,
    notes: Vec<NoteId>,
    x0: f32,
    x1: f32,
    /// ドラッグを始めようとしたか (始められなかったときに、動くたびに始め直さない)。
    tried: bool,
}

impl NoteScaleTool {
    pub(crate) fn new() -> Self {
        Self {
            kind: NoteScaleKind::Modulation,
            track: TrackId(0),
            notes: Vec::new(),
            x0: 0.0,
            x1: 0.0,
            tried: false,
        }
    }

    /// x の値を、持っている音符に当てるコマンド。
    fn command_at(&self, x: f32) -> Command {
        Command::SetNoteScale {
            track: self.track,
            kind: self.kind,
            notes: self.notes.clone(),
            scale: f64::from(percent_at(x, self.x0, self.x1)) / 100.0,
        }
    }
}

impl EditTool for NoteScaleTool {
    type Env<'a> = NoteScaleEnv<'a>;

    fn threshold(&self) -> f64 {
        DRAG_THRESHOLD_PX
    }

    /// スライダーは、画面上の x (絶対位置) の差だけで測る。
    fn distance(&self, press: Pos2, now: Pos2) -> f64 {
        (f64::from(now.x) - f64::from(press.x)).abs()
    }

    fn uses_transaction(&self) -> bool {
        true
    }

    /// 押した時点の対象を持つ。
    fn on_press(&mut self, _session: &mut Session, env: &mut NoteScaleEnv<'_>, _press: Pos2) {
        self.kind = env.kind;
        self.track = env.track;
        self.notes = env.notes.to_vec();
        self.x0 = env.x0;
        self.x1 = env.x1;
        self.tried = false;
    }

    /// 始めるのは 1 回だけ試す。 押してから動くまでに対象のトラックが消えていたら (Ctrl+Z など)、始めない。
    fn can_begin(&mut self, session: &Session, _env: &NoteScaleEnv<'_>) -> bool {
        if self.tried {
            return false;
        }
        self.tried = true;
        !self.notes.is_empty()
            && session
                .document()
                .tracks()
                .iter()
                .any(|track| track.id == self.track)
    }

    /// ドラッグ中の x の値を、トランザクションの仮の版に反映する。
    fn on_drag(
        &mut self,
        session: &mut Session,
        _env: &mut NoteScaleEnv<'_>,
        _press: Pos2,
        now: Pos2,
    ) {
        session.update_transaction(self.command_at(now.x));
    }

    /// クリックは、押した x の値にする 1 つのコマンド。 値が変わらなければ履歴を積まない。
    fn on_click(&mut self, session: &mut Session, _env: &mut NoteScaleEnv<'_>, press: Pos2) {
        session.apply(self.command_at(press.x));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_at_rounds_to_whole_percent() {
        // レールは x0 = 0、x1 = 200 (1 px が 1%)
        let cases = [
            (0.0, 0),
            (0.4, 0),
            (0.6, 1),
            (100.0, 100),
            (199.6, 200),
            (200.0, 200),
            (-10.0, 0),
            (250.0, 200),
        ];
        for (x, expected) in cases {
            assert_eq!(percent_at(x, 0.0, 200.0), expected, "x = {x}");
        }
    }

    #[test]
    fn ratio_of_percent_is_linear() {
        assert_eq!(ratio_of_percent(0), 0.0);
        assert_eq!(ratio_of_percent(100), 0.5);
        assert_eq!(ratio_of_percent(200), 1.0);
    }

    #[test]
    fn percent_of_scale_rounds_to_a_whole_percent_and_stays_in_range() {
        // 丸めの両側 (123.4% と 123.5%)
        assert_eq!(percent_of_scale(1.234), 123);
        assert_eq!(percent_of_scale(1.235), 124);
        assert_eq!(percent_of_scale(1.0), 100);
        // 端と、端の外 (手動値はコマンドが 0.0〜2.0 に収めるが、読んだ値でも壊れない)
        assert_eq!(percent_of_scale(0.0), 0);
        assert_eq!(percent_of_scale(2.0), 200);
        assert_eq!(percent_of_scale(2.5), 200);
        assert_eq!(percent_of_scale(-0.1), 0);
    }
}
