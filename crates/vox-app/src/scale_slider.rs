//! 揺れ・ふらつきの量のスライダー (f054)。 描画 (`show_scale_slider`) と、押す・動かす・離すの操作 (`NoteScaleTool`)。
//!
//! 見た目と値の動きは、インスペクターの音量・パンのスライダー (`slider::draw_slider`) とそろえる。 値は 0〜200% の
//! 整数で、位置と値は線形に対応する (`percent_at`、`ratio_of_percent`。 100% の位置だけは物理画素に合わせる)。 マウスでは
//! 100% に吸い付く (`snapped_percent_at`。 Alt を押している間は吸い付かない)。 枠 (キーボードのフォーカス) と
//! ← / → は、ほかのスライダーと同じ (`app/slider_focus.rs`)。 ガイドの ①-4 (f056) からも同じ部品を使う。
//!
//! `NoteScaleTool` は、クリックなら押した位置の値を 1 つのコマンドで、水平に 4 px 以上動かしたドラッグなら
//! 1 つのトランザクションで、押した時点で選んでいた音符すべてに `Command::SetNoteScale` を当てる。 対象の音符と
//! トラックは押した時点で決め、ドラッグの途中で選択が変わっても変えない。

use eframe::egui::{Align, Layout, Pos2, Response, Ui, vec2};
use vox_core::{Command, NoteId, NoteScaleKind, Session, TrackId};

use crate::availability::Availability;
use crate::edit_tool::EditTool;
use crate::interaction::DRAG_THRESHOLD_PX;
use crate::slider::{SLIDER_HEIGHT, SliderLayout, draw_slider, snaps};
use crate::theme;

/// スライダーの最大の値 (%)。 vox-core の `NOTE_SCALE_MAX` (2.0) の 100 倍。
pub(crate) const PERCENT_MAX: u32 = 200;
/// 名前の列の幅 (px)。
const NAME_COLUMN_WIDTH: f32 = 64.0;
/// 値の列の幅 (px)。
const VALUE_COLUMN_WIDTH: f32 = 48.0;
/// スライダーの幅の下限 (px)。
const MIN_SLIDER_WIDTH: f32 = 40.0;

/// 描いたスライダーの位置。 入力の当たり判定と、テストが読む値に使う。
pub(crate) type ScaleSliderLayout = SliderLayout;

/// スライダーの x に当たる、吸い付かないときの値 (整数の %、0〜200)。 `x0`〜`x1` の外は端の値。
/// Alt を押している間の割り当てで、吸い付きは `snapped_percent_at` が当てる。
///
/// 位置と値は線形だが、溝の中央 (100%) だけは物理画素の格子に合わせる。 ポインターは物理画素の位置にしか来ないので、
/// 溝の幅が奇数の物理画素のときは、中央が画素の境に来て、どの画素も 100% に当たらなくなる。 そこで、中央の物理座標を
/// 最も近い画素に丸めた位置を 100% とし、そこから両端へ (端の値は変えずに) 線形に値を割り当てる。 動かすのは 0.5 画素
/// 以下で、隣の画素の値は、線形の割り当てのまま。 `pixels_per_point` は画面の拡大率 (論理 px あたりの
/// 物理画素の数)。 正の有限な値でなければ、画素に合わせない。
pub(crate) fn percent_at(x: f32, x0: f32, x1: f32, pixels_per_point: f32) -> u32 {
    let (x, x0, x1) = (f64::from(x), f64::from(x0), f64::from(x1));
    if x1 <= x0 {
        return 0;
    }
    let center = snapped_center(x0, x1, f64::from(pixels_per_point));
    let ratio = if x <= center {
        piece_ratio(x, x0, center) * 0.5
    } else {
        0.5 + piece_ratio(x, center, x1) * 0.5
    };
    let percent = (ratio * f64::from(PERCENT_MAX)).round();
    // 割合は 0.0〜1.0 に収まっているので、整数にしても 0〜200 に収まる
    (percent as u32).min(PERCENT_MAX)
}

/// スライダーの x に当たる値 (整数の %)。 100% の位置 (`percent_at` が 100% にする画素) には吸い付き (`slider::snaps`)、
/// ほかは `percent_at` のまま。 Alt を押している (`alt`) 間は吸い付かない。
pub(crate) fn snapped_percent_at(
    x: f32,
    x0: f32,
    x1: f32,
    pixels_per_point: f32,
    alt: bool,
) -> u32 {
    let target = snapped_center(f64::from(x0), f64::from(x1), f64::from(pixels_per_point));
    if snaps(x, x0, x1, target, alt) {
        100
    } else {
        percent_at(x, x0, x1, pixels_per_point)
    }
}

/// 溝 `x0`〜`x1` の中央を、物理画素の格子に合わせた位置。 `x0`〜`x1` の中に収める。
fn snapped_center(x0: f64, x1: f64, pixels_per_point: f64) -> f64 {
    let center = (x0 + x1) / 2.0;
    if !(pixels_per_point.is_finite() && pixels_per_point > 0.0) {
        return center;
    }
    let snapped = (center * pixels_per_point).round() / pixels_per_point;
    snapped.clamp(x0.min(x1), x0.max(x1))
}

/// `from`〜`to` に対する `x` の位置の割合 (0.0〜1.0。 範囲の外は端。 範囲が空なら 0.0)。
fn piece_ratio(x: f64, from: f64, to: f64) -> f64 {
    let width = to - from;
    if width <= 0.0 {
        return 0.0;
    }
    ((x - from) / width).clamp(0.0, 1.0)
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

/// 揺れの名前のラベルのホバーで出す説明 (spec.md の `## ボーカル編集` と同じ文)。
const MODULATION_HINT: &str =
    "ビブラートなどの速い音の高さの動きの量です。100% で元のまま、0% で動きがなくなります";
/// ふらつきの名前のラベルのホバーで出す説明 (spec.md の `## ボーカル編集` と同じ文)。
const DRIFT_HINT: &str =
    "音符の中でゆっくり上下する音の高さのずれの量です。100% で元のまま、0% でずれがなくなります";

/// 名前のラベルのホバーで出す説明。
fn hint_of(kind: NoteScaleKind) -> &'static str {
    match kind {
        NoteScaleKind::Modulation => MODULATION_HINT,
        NoteScaleKind::Drift => DRIFT_HINT,
    }
}

/// 名前・スライダー・値 (`100%` の形) を横に並べた行を描く。 `width` は行の幅で、スライダーの幅は
/// そこから名前の列と値の列を引いた幅 (下限 40 px)。 `availability` が使えないなら無効 (薄く描き、読み上げでも無効) で、
/// スライダーの部分のホバーで理由を出す。
/// `hint` が真なら、名前のラベルにホバーで説明を出す (有効でも無効でも。 値の欄は変えない)。
/// 描いたスライダーの位置を返す。 押す・動かす・離すは `NoteScaleTool` が扱う。
pub(crate) fn show_scale_slider(
    ui: &mut Ui,
    width: f32,
    kind: NoteScaleKind,
    percent: u32,
    availability: Availability,
    hint: bool,
) -> ScaleSliderLayout {
    let (name, accessible_label) = labels(kind);
    ui.add_enabled_ui(availability.enabled(), |ui| {
        // 欄もボタンもない行は、高さをスライダーの高さにする
        ui.spacing_mut().interact_size.y = SLIDER_HEIGHT;
        ui.horizontal(|ui| {
            let spacing = ui.spacing().item_spacing.x;
            let slider_width = (width - NAME_COLUMN_WIDTH - VALUE_COLUMN_WIDTH - 2.0 * spacing)
                .max(MIN_SLIDER_WIDTH);
            let name_label = fixed_column(ui, NAME_COLUMN_WIDTH, name);
            if hint {
                // スライダーが無効 (音符を選んでいない) のときも、同じ説明を出す
                let text = hint_of(kind);
                let name_label = theme::hover_text(name_label, text);
                theme::disabled_hover_text(name_label, text);
            }
            let (response, layout) = draw_slider(
                ui,
                slider_width,
                ratio_of_percent(percent),
                f64::from(percent),
                accessible_label,
                false,
            );
            theme::hints(response, None, availability.reason());
            fixed_column(ui, VALUE_COLUMN_WIDTH, &format!("{percent}%"));
            layout
        })
        .inner
    })
    .inner
}

/// 幅 `width` の列を 1 つ取り、左寄せで縦中央に `text` を置く。 文字の幅によらず、列の幅は変わらない
/// (名前と値の列がそろい、スライダーの位置が行によらず同じになる)。 `text` のラベルの `Response` を返す。
fn fixed_column(ui: &mut Ui, width: f32, text: &str) -> Response {
    ui.allocate_ui_with_layout(
        vec2(width, SLIDER_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            // 文字が短くても、列の大きさを保つ
            ui.set_min_size(vec2(width, SLIDER_HEIGHT));
            ui.label(text)
        },
    )
    .inner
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
    /// 画面の拡大率 (論理 px あたりの物理画素の数)。 100% の位置を物理画素に合わせるのに使う。
    pub pixels_per_point: f32,
    /// Alt を押しているか (押している間は吸い付かない)。 値を決める出来事 (動く・離す) で読む。
    pub alt: bool,
}

impl NoteScaleEnv<'static> {
    /// 押す以外の出来事 (動く・離す・取り消し) に渡す、Alt のほかは何も持たない env。
    pub(crate) fn idle(alt: bool) -> Self {
        Self {
            kind: NoteScaleKind::Modulation,
            track: TrackId(0),
            notes: &[],
            x0: 0.0,
            x1: 0.0,
            pixels_per_point: 1.0,
            alt,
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
    pixels_per_point: f32,
    /// ドラッグを始めようとしたか (始められなかったときに、動くたびに始め直さない)。
    tried: bool,
    /// ドラッグで最後に値を当てた、ポインターの位置と Alt。
    applied_pointer: Pos2,
    applied_alt: bool,
}

impl NoteScaleTool {
    pub(crate) fn new() -> Self {
        Self {
            kind: NoteScaleKind::Modulation,
            track: TrackId(0),
            notes: Vec::new(),
            x0: 0.0,
            x1: 0.0,
            pixels_per_point: 1.0,
            tried: false,
            applied_pointer: Pos2::ZERO,
            applied_alt: false,
        }
    }

    /// ドラッグで最後に当てた Alt が `alt` と違えば、当て直すポインターの位置。 ドラッグの最中にだけ使う。
    pub(crate) fn pointer_to_reapply(&self, alt: bool) -> Option<Pos2> {
        (self.applied_alt != alt).then_some(self.applied_pointer)
    }

    /// x の値を、持っている音符に当てるコマンド。
    fn command_at(&self, x: f32, alt: bool) -> Command {
        Command::SetNoteScale {
            track: self.track,
            kind: self.kind,
            notes: self.notes.clone(),
            scale: f64::from(snapped_percent_at(
                x,
                self.x0,
                self.x1,
                self.pixels_per_point,
                alt,
            )) / 100.0,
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
        self.pixels_per_point = env.pixels_per_point;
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

    /// ドラッグ中の x の値を、トランザクションの仮の版に反映する。 仮の版は押した時点の版に当てて作り直す
    /// (途中で 100% の位置を通って手動値がなくなっても、補正の保留の印が外れたままにならない)。
    fn on_drag(
        &mut self,
        session: &mut Session,
        env: &mut NoteScaleEnv<'_>,
        _press: Pos2,
        now: Pos2,
    ) {
        self.applied_pointer = now;
        self.applied_alt = env.alt;
        session.update_transaction_from_base(self.command_at(now.x, env.alt));
    }

    /// クリックは、押した x の値にする 1 つのコマンド。 値が変わらなければ履歴を積まない。 吸い付くかは、離した時点の
    /// Alt で決める。
    fn on_click(&mut self, session: &mut Session, env: &mut NoteScaleEnv<'_>, press: Pos2) {
        session.apply(self.command_at(press.x, env.alt));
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
            assert_eq!(percent_at(x, 0.0, 200.0, 1.0), expected, "x = {x}");
        }
    }

    #[test]
    fn percent_at_reaches_100_on_exactly_one_physical_pixel() {
        // (x0, x1, 拡大率, 100% になる物理画素の番号)。 中央 (x0 + x1) / 2 の物理座標に最も近い画素。
        // 溝の幅が偶数 (200) と奇数 (201、199) で、拡大率 1.0・1.25・1.5 のそれぞれ
        let cases: [(f32, f32, f32, i32); 11] = [
            (0.0, 200.0, 1.0, 100),
            (0.0, 201.0, 1.0, 101),
            (10.0, 211.0, 1.0, 111),
            (0.0, 200.0, 1.25, 125),
            (0.0, 201.0, 1.25, 126),
            (0.0, 200.0, 1.5, 150),
            (0.0, 201.0, 1.5, 151),
            (0.0, 199.0, 1.5, 149),
            // 奇数の溝の幅 (139)。 整数の位置では 100% に届かなかった幅
            (0.0, 139.0, 1.0, 70),
            (0.0, 139.0, 1.25, 87),
            (0.0, 139.0, 1.5, 104),
        ];
        for (x0, x1, ppp, expected) in cases {
            // 物理画素の格子上のポインターの位置 (論理 px) を、範囲の外も含めて調べる
            let last = (x1 * ppp).ceil() as i32 + 3;
            let hits: Vec<i32> = (-3..=last)
                .filter(|&pixel| percent_at(pixel as f32 / ppp, x0, x1, ppp) == 100)
                .collect();
            assert_eq!(hits, vec![expected], "x0 = {x0}, x1 = {x1}, ppp = {ppp}");
        }
    }

    #[test]
    fn snapped_percent_at_is_100_within_4_px_of_the_100_percent_pixel() {
        // (x1, 拡大率, 100% になる物理画素の番号の最初と最後, そのすぐ外の画素の値)。 x0 は 0
        let cases: [(f32, f32, i32, i32, u32, u32); 4] = [
            (200.0, 1.0, 96, 104, 95, 105),
            (201.0, 1.0, 97, 105, 95, 105),
            (201.0, 1.25, 121, 131, 95, 105),
            (201.0, 1.5, 145, 157, 95, 105),
        ];
        for (x1, ppp, first, last, before, after) in cases {
            let at = |pixel: i32| snapped_percent_at(pixel as f32 / ppp, 0.0, x1, ppp, false);
            // 物理画素の格子上のポインターの位置を、範囲の外も含めて調べる
            let end = (x1 * ppp).ceil() as i32 + 3;
            let hits: Vec<i32> = (-3..=end).filter(|&pixel| at(pixel) == 100).collect();
            assert_eq!(
                hits,
                (first..=last).collect::<Vec<i32>>(),
                "x1 = {x1}, ppp = {ppp}"
            );
            assert_eq!(at(first - 1), before, "x1 = {x1}, ppp = {ppp}: 手前");
            assert_eq!(at(last + 1), after, "x1 = {x1}, ppp = {ppp}: 後ろ");
        }
    }

    #[test]
    fn snapped_percent_at_with_alt_uses_the_linear_mapping() {
        for (x, expected) in [(96.0, 96), (99.0, 99), (100.0, 100), (104.0, 104)] {
            assert_eq!(
                snapped_percent_at(x, 0.0, 200.0, 1.0, true),
                expected,
                "x = {x}"
            );
        }
    }

    #[test]
    fn percent_at_is_zero_for_an_empty_rail() {
        assert_eq!(percent_at(5.0, 10.0, 10.0, 1.0), 0);
        assert_eq!(percent_at(50.0, 10.0, 10.0, 1.0), 0);
        assert_eq!(percent_at(5.0, 10.0, 0.0, 1.0), 0);
    }

    #[test]
    fn percent_at_keeps_the_values_next_to_100() {
        // Alt を押している間の割り当てでは、100% のすぐ隣の画素 (中央の画素の 1 つ左・右) は 99% と 101%。
        // レールは幅 201、拡大率 1.0
        assert_eq!(percent_at(100.0, 0.0, 201.0, 1.0), 99);
        assert_eq!(percent_at(101.0, 0.0, 201.0, 1.0), 100);
        assert_eq!(percent_at(102.0, 0.0, 201.0, 1.0), 101);
        // 幅 139、拡大率 1.0
        assert_eq!(percent_at(69.0, 0.0, 139.0, 1.0), 99);
        assert_eq!(percent_at(70.0, 0.0, 139.0, 1.0), 100);
        assert_eq!(percent_at(71.0, 0.0, 139.0, 1.0), 101);
        // 幅 200、拡大率 1.0
        assert_eq!(percent_at(99.0, 0.0, 200.0, 1.0), 99);
        assert_eq!(percent_at(101.0, 0.0, 200.0, 1.0), 101);
        // 端はそのまま 0% と 200%
        assert_eq!(percent_at(0.0, 0.0, 201.0, 1.0), 0);
        assert_eq!(percent_at(201.0, 0.0, 201.0, 1.0), 200);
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
