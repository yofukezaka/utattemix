//! ツールバー。 左から、履歴 (元に戻す・やり直す)、再生コントローラー (先頭へ・停止・再生 / 一時停止・ループ再生)、
//! 表示 (再生位置・小節・BPM・拍子)、キーの選択、右端に比較の部品を並べる。
//!
//! ボタンはアイコンだけで、名前の文字は描かない。 名前は読み上げの名前とツールチップで出す (`named_button`)。
//! キーのある操作のツールチップは `<名前> (<キー>)` にし、押せない元に戻す・やり直すは 2 行目に理由を出す。
//! アイコンはフォントの記号に頼らず、図形で描く。 小節・BPM・拍子は、再生位置のものを出す。 小節は読み取り専用の
//! 欄で、BPM と拍子は「テンポと拍子」の画面を開閉するボタンである。
//! キーの選択は有効で、一覧で選んだものを `SetKey` か `ResetKey` として返す。 比較の部品 (比較対象の選択と「左右で比較」) も有効で、
//! 選んだ値を `SetCompareTarget`・`SetSplitCompare` として返す (「オリジナル」は Phase 4 まで選べない無効の項目)。
//! 押されたボタンは `ToolbarCommand` として返し、
//! 実行はアプリが行う (この部品は `Session` に触れない)。

use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, Margin, Painter, Rect, Shape, Stroke, Ui, pos2,
    vec2,
};

use vox_core::{CompareTarget, GridPosition, KeyChoice, MusicalKey, SongKey, TrackKey};

use crate::availability::{Availability, NOT_YET};
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
use crate::{menu_style, named_button, theme};

/// アイコンのボタンの大きさ (px)。 高さは、表示の部品、BPM と拍子のボタン、選択も同じ。
const BUTTON_WIDTH: f32 = 32.0;
const BUTTON_HEIGHT: f32 = 32.0;
/// 表示の部品の枠線の太さ (px)。
const READOUT_STROKE_WIDTH: i8 = 1;
/// 表示の部品の、枠線の内側の左右の余白 (px)。 枠線と合わせて、ボタンの左右の余白と同じにする。
const READOUT_MARGIN: i8 = theme::PART_PADDING.x as i8 - READOUT_STROKE_WIDTH;
/// 同じ区分のボタンの間 (px)。
const BUTTON_GAP: f32 = 4.0;
/// 区分の間 (px)。 ボタンの端どうしの間隔 (直前のボタンの後ろの間隔 `BUTTON_GAP` を含む)。
const SECTION_GAP: f32 = 12.0;
/// 再生位置の表示の最小の幅 (px)。 数字が増減しても、後ろの部品が動かないようにする。
const POSITION_MIN_WIDTH: f32 = 64.0;
/// 小節と拍の欄の最小の幅を決める文字の位置 (`999 小節 6 拍`)。
const WIDEST_BAR_BEAT: GridPosition = GridPosition {
    bar: Some(999),
    beat: 6,
};
/// BPM のボタンの説明。
const BPM_BUTTON_HINT: &str = "曲の速さです。 押すと「テンポと拍子」の画面が開きます。";
/// 拍子のボタンのツールチップ。
const TIME_SIGNATURE_BUTTON_HINT: &str = "テンポと拍子";
/// 「左右で比較」の説明。 ツールバーと「再生」メニューで出す。
pub(crate) const SPLIT_COMPARE_HINT: &str =
    "左から比較する音、右から補正後の音を流します。 「比較なし」のときは変わりません。";
/// 「曲のキーと同じ」の説明。
const SAME_AS_SONG_HINT: &str = "画面の上で選んだ曲のキーを、このトラックにも使います。";
/// 小節と拍の、値がないときの表示。 BPM は `NO_BPM`。
const NO_VALUE: &str = "—";
const NO_BPM: &str = "— BPM";
/// キーがないときの表示と、キーの選択の読み上げの名前。
pub(crate) const NO_KEY: &str = "キーなし";
const KEY_NAME: &str = "キー";
/// 判定値を使っているキーの表示に付ける文字で、一覧の候補の見出し。
const ESTIMATED: &str = "推定";
/// 曲のキーの一覧の、候補の後ろの見出し。
const ALL_KEYS: &str = "すべてのキー";
/// 曲のキーの手の値を消す項目。
const RESET_KEY: &str = "自動判定の値に戻す";
/// トラックのキーが曲のキーに従うときの表示。
const SAME_AS_SONG: &str = "曲のキーと同じ";
/// 比較対象の選択肢 (上から)。
pub(crate) const COMPARE_TARGETS: [CompareTarget; 3] = [
    CompareTarget::None,
    CompareTarget::Uncorrected,
    CompareTarget::Original,
];

/// 比較対象の表示の名前。
pub(crate) fn compare_target_label(target: CompareTarget) -> &'static str {
    match target {
        CompareTarget::None => "比較なし",
        CompareTarget::Uncorrected => "補正前",
        CompareTarget::Original => "オリジナル",
    }
}

/// 比較対象のうち、選べるもの。 「オリジナル」は Phase 4 まで選べない。
pub(crate) fn compare_target_enabled(target: CompareTarget) -> bool {
    target != CompareTarget::Original
}

/// 比較対象を選べるかと、選べないときの理由。 ツールバーの一覧と「再生」メニューで使う。
pub(crate) fn compare_target_availability(target: CompareTarget) -> Availability {
    Availability::when(compare_target_enabled(target), || Some(NOT_YET))
}
/// アイコンの線の太さ (px)。
const ICON_STROKE_WIDTH: f32 = 1.6;

/// ツールバーが描くために読む状態。
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarState {
    /// 元に戻せるかと、戻せないときの理由。
    pub undo: Availability,
    /// やり直せるかと、やり直せないときの理由。
    pub redo: Availability,
    pub playing: bool,
    pub looping: bool,
    /// 再生位置の表示 (`m:ss.mmm`)。
    pub position: String,
    /// 再生位置の小節と拍の表示。
    pub bar_beat: String,
    /// 再生位置の区切りの BPM の表示。
    pub bpm: String,
    /// 拍子の表示。
    pub time_signature: &'static str,
    /// 「テンポと拍子」の画面が開いているか。
    pub tempo_window_open: bool,
    /// 曲のキーの判定値と手の値。
    pub key: SongKey,
    /// 比較対象 (「比較して聴く」)。
    pub compare_target: CompareTarget,
    /// 「左右で比較」がオンか。
    pub split_compare: bool,
}

/// ツールバーで押されたボタン。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarCommand {
    Undo,
    Redo,
    ToStart,
    Stop,
    PlayPause,
    /// ループ再生を、指定した状態にする。 オンにするときは、範囲選択をループ範囲にして外す (ループ範囲に
    /// できないときは外すだけ)。
    SetLoop(bool),
    /// 選択範囲をループ範囲にして、範囲選択を外す (「再生」メニューだけが返す)。
    LoopSelection,
    /// ループ範囲を消す (「再生」メニューだけが返す)。
    ClearLoopRange,
    /// キーを、指定したキー (`None` は「キーなし」) にする。
    SetKey(Option<MusicalKey>),
    /// キーの手の値を消し、判定値に戻す。
    ResetKey,
    /// 比較対象を、指定したものにする。
    SetCompareTarget(CompareTarget),
    /// 「左右で比較」を、指定した状態にする。
    SetSplitCompare(bool),
    /// 「テンポと拍子」の画面を開閉する (BPM か拍子のボタン)。
    ToggleTempoWindow,
}

/// 曲のキーの一覧で選ばれたもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SongKeyChoice {
    /// このキー (`None` は「キーなし」) にする。
    Set(Option<MusicalKey>),
    /// 自動判定の値に戻す。
    Reset,
}

/// ツールバーとガイドの選択は、同じコマンドの経路で実行する。
impl From<SongKeyChoice> for ToolbarCommand {
    fn from(choice: SongKeyChoice) -> Self {
        match choice {
            SongKeyChoice::Set(key) => ToolbarCommand::SetKey(key),
            SongKeyChoice::Reset => ToolbarCommand::ResetKey,
        }
    }
}

/// ツールバーを描いた結果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolbarOutput {
    /// 押されたボタン。
    pub command: Option<ToolbarCommand>,
    /// BPM のボタンの左端の x。 「テンポと拍子」の画面を開く位置に使う。
    pub bpm_left: f32,
}

/// ボタンのアイコン。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Icon {
    Undo,
    Redo,
    ToStart,
    Stop,
    Play,
    Pause,
    Loop,
}

/// ツールバーの中身を描き、押されたボタンと BPM のボタンの位置を返す。
pub fn show(ui: &mut Ui, state: &ToolbarState) -> ToolbarOutput {
    let mut command = None;
    let mut bpm_left = 0.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = BUTTON_GAP;
        // 履歴
        let undo_key = Some(ShortcutAction::Undo);
        if icon_button(ui, "元に戻す", undo_key, state.undo, Icon::Undo) {
            command = Some(ToolbarCommand::Undo);
        }
        let redo_key = Some(ShortcutAction::Redo);
        if icon_button(ui, "やり直す", redo_key, state.redo, Icon::Redo) {
            command = Some(ToolbarCommand::Redo);
        }
        ui.add_space(SECTION_GAP - BUTTON_GAP);

        // 再生コントローラー
        let always = Availability::ENABLED;
        if icon_button(ui, "先頭へ", None, always, Icon::ToStart) {
            command = Some(ToolbarCommand::ToStart);
        }
        if icon_button(ui, "停止", None, always, Icon::Stop) {
            command = Some(ToolbarCommand::Stop);
        }
        let (name, icon) = if state.playing {
            ("一時停止", Icon::Pause)
        } else {
            ("再生", Icon::Play)
        };
        let play_key = Some(ShortcutAction::PlayPause);
        if icon_button(ui, name, play_key, always, icon) {
            command = Some(ToolbarCommand::PlayPause);
        }
        if loop_button(ui, state.looping) {
            command = Some(ToolbarCommand::SetLoop(!state.looping));
        }
        ui.add_space(SECTION_GAP - BUTTON_GAP);

        // 表示
        readout(ui, &state.position, POSITION_MIN_WIDTH);
        let bar_beat_width = text_width(
            ui,
            &format_bar_beat(Some(WIDEST_BAR_BEAT)),
            egui::TextStyle::Body,
        );
        readout(ui, &state.bar_beat, bar_beat_width);
        let open = state.tempo_window_open;
        let bpm = tempo_button(ui, &state.bpm, open, BPM_BUTTON_HINT);
        bpm_left = bpm.rect.left();
        let time_signature =
            tempo_button(ui, state.time_signature, open, TIME_SIGNATURE_BUTTON_HINT);
        if bpm.clicked() || time_signature.clicked() {
            command = Some(ToolbarCommand::ToggleTempoWindow);
        }
        if let Some(choice) = key_select(ui, &state.key) {
            command = Some(choice.into());
        }

        // 右端: 比較の部品。 右から左へ置くため、チェック、選択、文字の順に加える
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut split_compare = state.split_compare;
            let response = theme::checkbox(ui, &mut split_compare, "左右で比較", true);
            if theme::hover_text(response, SPLIT_COMPARE_HINT).changed() {
                command = Some(ToolbarCommand::SetSplitCompare(split_compare));
            }
            if let Some(target) = compare_select(ui, state.compare_target) {
                command = Some(ToolbarCommand::SetCompareTarget(target));
            }
            ui.label("比較して聴く");
        });
    });
    ToolbarOutput { command, bpm_left }
}

/// 文字が `text` の、「テンポと拍子」の画面を開閉するボタン。 画面が開いている間は選択の見た目にする。
/// ホバーで `hint` を出す。
fn tempo_button(ui: &mut Ui, text: &str, open: bool, hint: &str) -> egui::Response {
    let button = egui::Button::new(text).selected(open);
    theme::hover_text(ui.add(button), hint)
}

/// 比較対象の選択を描く。 一覧は「比較なし」「補正前」「オリジナル」で、選ばれたものを返す。
/// 「オリジナル」は無効の項目として並べる。 すでに選んでいるものを選んでも返さない。
fn compare_select(ui: &mut Ui, current: CompareTarget) -> Option<CompareTarget> {
    let width = select_width(ui, COMPARE_TARGETS.into_iter().map(compare_target_label));
    let mut chosen = None;
    let combo = egui::ComboBox::from_id_salt("compare_target")
        .selected_text(compare_target_label(current))
        .width(width);
    menu_style::combo_box(combo)
        .show_ui(ui, |ui| {
            for target in COMPARE_TARGETS {
                let is_selected = target == current;
                let availability = compare_target_availability(target);
                let label = compare_target_label(target);
                let response =
                    menu_style::list_item(ui, is_selected, availability.enabled(), label);
                if theme::hints(response, None, availability.reason()).clicked() && !is_selected {
                    chosen = Some(target);
                }
            }
        })
        .response
        .accessible_name("比較対象");
    chosen
}

/// キーの項目。 「キーなし」(`None`) と 24 種のキーを、一覧に出す順に並べた値と文言。
fn key_items() -> impl Iterator<Item = (Option<MusicalKey>, &'static str)> {
    let keys = MusicalKey::ALL.iter().map(|key| (Some(*key), key.name()));
    std::iter::once((None, NO_KEY)).chain(keys)
}

/// 曲のキーの選択を描き、一覧で選ばれたものを返す。 閉じているときは有効なキーを出し、判定値を使っていれば
/// `推定` を付ける。
///
/// 一覧は「キーなし」と 24 種のキーである。 判定値があるときは、その前に見出し `推定`、判定値の 3 つのキー (可能性の
/// 高い順)、`自動判定の値に戻す` (手の値があるときだけ)、見出し `すべてのキー` を置く。 有効なキーは、候補の側と
/// すべてのキーの側の両方を選択の見た目にする。 すでに選んでいるものを選んでも返す (何も変えないかはコマンドが決める)。
pub(crate) fn key_select(ui: &mut Ui, song_key: &SongKey) -> Option<SongKeyChoice> {
    let current = song_key.effective();
    let name = current.map_or(NO_KEY, MusicalKey::name);
    let selected = if song_key.is_estimated() {
        estimated_text(name)
    } else {
        name.to_string()
    };
    // 判定値の有無で後ろの部品が動かないように、いつも `推定` の付いた最も長い表示の幅にする
    let marked: Vec<String> = key_items().map(|(_, name)| estimated_text(name)).collect();
    let width = select_width(ui, marked.iter().map(String::as_str));
    let mut chosen = None;
    let combo = egui::ComboBox::from_id_salt("key_select")
        .selected_text(selected)
        .width(width);
    menu_style::combo_box(combo)
        .show_ui(ui, |ui| {
            if let Some(candidates) = song_key.detected {
                menu_style::list_heading(ui, ESTIMATED);
                // すべてのキーの側の同じ名前の項目と、部品の識別子と読み上げの名前が重ならないようにする
                ui.push_id("candidates", |ui| {
                    for key in candidates {
                        let selected = current == Some(key);
                        let response = menu_style::list_item(ui, selected, true, key.name())
                            .accessible_name(format!("{ESTIMATED} {}", key.name()));
                        if response.clicked() {
                            chosen = Some(SongKeyChoice::Set(Some(key)));
                        }
                    }
                });
                if song_key.manual.is_some()
                    && menu_style::list_item(ui, false, true, RESET_KEY).clicked()
                {
                    chosen = Some(SongKeyChoice::Reset);
                }
                menu_style::list_heading(ui, ALL_KEYS);
            }
            for (key, name) in key_items() {
                if menu_style::list_item(ui, key == current, true, name).clicked() {
                    chosen = Some(SongKeyChoice::Set(key));
                }
            }
        })
        .response
        .accessible_name(KEY_NAME);
    chosen
}

/// 判定値を使っているキーの表示 `E major 推定`。
fn estimated_text(name: &str) -> String {
    format!("{name} {ESTIMATED}")
}

/// トラックのキーの選択を描く。 一覧は「曲のキーと同じ」「キーなし」と 24 種のキーで、選ばれたものを返す。
/// すでに選んでいるものを選んでも返さない。 `label` は、欄の名前の部品の識別子。
pub(crate) fn track_key_select(
    ui: &mut Ui,
    current: TrackKey,
    label: egui::Id,
) -> Option<TrackKey> {
    let own = key_items().map(|(key, name)| (TrackKey::Own(KeyChoice::from(key)), name));
    let items: Vec<_> = std::iter::once((TrackKey::SameAsSong, SAME_AS_SONG))
        .chain(own)
        .collect();
    let described = Some((TrackKey::SameAsSong, SAME_AS_SONG_HINT));
    let (chosen, response) =
        list_select_described(ui, "track_key_select", current, &items, described);
    // 名前を先に付ける。 名前のない部品に吹き出しを付けると、egui が吹き出しの文を読み上げの名前にする
    let response = response.labelled_by(label);
    if current == TrackKey::SameAsSong {
        theme::hover_text(response, SAME_AS_SONG_HINT);
    }
    chosen
}

/// 値と文言の組 `items` から 1 つを選ぶ部品を描き、選ばれた値 (選んでいる値を選んだときは `None`) と、
/// 選択の部品の応答を返す。 選択の幅は、一覧の最も長い文言が切れない幅にして、選ぶ文言が変わっても
/// 後ろの部品が動かないようにする。
pub(crate) fn list_select<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    current: T,
    items: &[(T, &'static str)],
) -> (Option<T>, egui::Response) {
    list_select_described(ui, id_salt, current, items, None)
}

/// `list_select` と同じだが、`described` があれば、一覧のその値の項目のホバーで説明を出す。
fn list_select_described<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: &str,
    current: T,
    items: &[(T, &'static str)],
    described: Option<(T, &str)>,
) -> (Option<T>, egui::Response) {
    let width = select_width(ui, items.iter().map(|(_, text)| *text));
    let selected = items
        .iter()
        .find(|(value, _)| *value == current)
        .map_or("", |(_, text)| text);
    let mut chosen = None;
    let combo = egui::ComboBox::from_id_salt(id_salt)
        .selected_text(selected)
        .width(width);
    let response = menu_style::combo_box(combo)
        .show_ui(ui, |ui| {
            for &(value, text) in items {
                let is_selected = value == current;
                let mut response = menu_style::list_item(ui, is_selected, true, text);
                if let Some((target, hint)) = described
                    && target == value
                {
                    response = theme::hover_text(response, hint);
                }
                if response.clicked() && !is_selected {
                    chosen = Some(value);
                }
            }
        })
        .response;
    (chosen, response)
}

/// 選択の部品で、`texts` のどれを選んでいても切れない幅 (`ComboBox::width` に渡す値)。
fn select_width<'a>(ui: &Ui, texts: impl Iterator<Item = &'a str>) -> f32 {
    let widest = texts
        .map(|text| text_width(ui, text, egui::TextStyle::Button))
        .fold(0.0_f32, f32::max);
    let spacing = ui.spacing();
    widest + spacing.icon_width + spacing.icon_spacing + spacing.button_padding.x * 2.0
}

/// 今のフォント (`style` の書体) で、`text` を折り返さずに描くときの幅 (px)。
fn text_width(ui: &Ui, text: &str, style: egui::TextStyle) -> f32 {
    let font = style.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE)
        .size()
        .x
}

/// 名前が `name` のアイコンのボタンを 32 × 32 px で置き、押されたかを返す。 再生のボタン (再生・一時停止) は、
/// 背景を強調の色 (ホバーで明るく、押している間は暗く)、アイコンを濃い色で描く。 `shortcut` があれば、
/// ツールチップの名前の後ろにキーを添える。
fn icon_button(
    ui: &mut Ui,
    name: &str,
    shortcut: Option<ShortcutAction>,
    availability: Availability,
    icon: Icon,
) -> bool {
    let rect = button_rect(ui);
    let hint = match shortcut {
        Some(action) => format!("{name} ({})", ShortcutTable::menu_text(action)),
        None => name.to_string(),
    };
    named_button::show(
        ui,
        rect,
        name,
        &hint,
        availability,
        |painter, rect, color, response| {
            paint_button_icon(painter, rect, color, response, icon);
        },
    )
    .clicked()
}

/// ループ再生のボタン。 オンの間は押した状態の見た目で、読み上げにもオンを出す。
fn loop_button(ui: &mut Ui, looping: bool) -> bool {
    let rect = button_rect(ui);
    named_button::show_toggle(
        ui,
        rect,
        "ループ再生",
        "ループ再生",
        Availability::ENABLED,
        looping,
        |painter, rect, color, _| {
            paint_icon(painter, rect, color, Icon::Loop);
        },
    )
    .clicked()
}

/// ボタンを置く 32 × 32 px の場所を、配置のカーソルから取る。
fn button_rect(ui: &mut Ui) -> Rect {
    ui.allocate_space(vec2(BUTTON_WIDTH, BUTTON_HEIGHT)).1
}

fn paint_button_icon(
    painter: &Painter,
    rect: Rect,
    color: Color32,
    response: &egui::Response,
    icon: Icon,
) {
    if matches!(icon, Icon::Play | Icon::Pause) {
        let fill = if response.is_pointer_button_down_on() {
            theme::ACCENT_PRESSED
        } else if response.hovered() {
            theme::ACCENT_HOVERED
        } else {
            theme::ACCENT
        };
        painter.rect_filled(rect, CornerRadius::same(theme::PART_CORNER_RADIUS), fill);
        paint_icon(painter, rect, theme::ON_ACCENT, icon);
    } else {
        paint_icon(painter, rect, color, icon);
    }
}

/// 枠線 (`theme::BORDER`) の中に文字だけを置く表示の部品。 高さは `BUTTON_HEIGHT` で、文字は縦の中央に置く。
/// `min_width` は文字の最小の幅 (0 なら指定なし)。
fn readout(ui: &mut Ui, text: &str, min_width: f32) {
    egui::Frame::NONE
        .stroke(Stroke::new(f32::from(READOUT_STROKE_WIDTH), theme::BORDER))
        .corner_radius(CornerRadius::same(theme::PART_CORNER_RADIUS))
        .inner_margin(Margin::symmetric(READOUT_MARGIN, 0))
        .show(ui, |ui| {
            let height = BUTTON_HEIGHT - 2.0 * f32::from(READOUT_STROKE_WIDTH);
            let size = vec2(min_width, height);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(size);
                ui.add(egui::Label::new(text).selectable(false));
            });
        });
}

/// `rect` の中心に、色 `color` でアイコンを描く。 大きさは 12 px 角ほど。
fn paint_icon(painter: &Painter, rect: Rect, color: Color32, icon: Icon) {
    let center = rect.center();
    let stroke = Stroke::new(ICON_STROKE_WIDTH, color);
    // 中心からの相対の位置
    let at = |x: f32, y: f32| pos2(center.x + x, center.y + y);
    let fill = |points: Vec<egui::Pos2>| {
        painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
    };
    match icon {
        Icon::Undo => paint_turn_arrow(painter, center, stroke, 1.0),
        Icon::Redo => paint_turn_arrow(painter, center, stroke, -1.0),
        Icon::ToStart => {
            painter.line_segment([at(-5.0, -5.5), at(-5.0, 5.5)], stroke);
            fill(vec![at(5.5, -5.5), at(5.5, 5.5), at(-2.5, 0.0)]);
        }
        Icon::Stop => {
            painter.rect_filled(
                Rect::from_center_size(center, vec2(10.0, 10.0)),
                CornerRadius::same(1),
                color,
            );
        }
        Icon::Play => fill(vec![at(-4.0, -6.0), at(-4.0, 6.0), at(6.0, 0.0)]),
        Icon::Pause => {
            for left in [-5.0, 1.5] {
                painter.rect_filled(
                    Rect::from_min_max(at(left, -6.0), at(left + 3.5, 6.0)),
                    CornerRadius::ZERO,
                    color,
                );
            }
        }
        Icon::Loop => {
            // 上の矢印 (右向き) と、下の矢印 (左向き) で輪にする
            painter.add(Shape::line(
                vec![at(-6.0, 1.0), at(-6.0, -3.0), at(2.0, -3.0)],
                stroke,
            ));
            fill(vec![at(1.5, -6.5), at(6.5, -3.0), at(1.5, 0.5)]);
            painter.add(Shape::line(
                vec![at(6.0, -1.0), at(6.0, 3.0), at(-2.0, 3.0)],
                stroke,
            ));
            fill(vec![at(-1.5, 6.5), at(-6.5, 3.0), at(-1.5, -0.5)]);
        }
    }
}

/// 曲がった矢印。 `direction` が 1.0 なら左向きの矢じり (元に戻す)、-1.0 なら左右を反転して右向き (やり直す)。
fn paint_turn_arrow(painter: &Painter, center: egui::Pos2, stroke: Stroke, direction: f32) {
    let at = |x: f32, y: f32| pos2(center.x + direction * x, center.y + y);
    // 矢じりから右へ伸び、右側で下へ折り返して左へ戻る
    painter.add(Shape::line(
        vec![
            at(-3.0, -3.0),
            at(2.0, -3.0),
            at(4.5, -2.0),
            at(5.5, 0.5),
            at(4.5, 3.0),
            at(2.0, 4.0),
            at(-3.0, 4.0),
        ],
        stroke,
    ));
    painter.add(Shape::convex_polygon(
        vec![at(-6.5, -3.0), at(-2.5, -6.5), at(-2.5, 0.5)],
        stroke.color,
        Stroke::NONE,
    ));
}

/// 小節と拍の表示 `12 小節 3 拍`。 テンポがない (`None`) ときと、小節番号のない所では `—`。
pub fn format_bar_beat(position: Option<GridPosition>) -> String {
    match position {
        Some(GridPosition {
            bar: Some(bar),
            beat,
        }) => format!("{bar} 小節 {beat} 拍"),
        _ => NO_VALUE.to_string(),
    }
}

/// BPM の数字の表示。 四捨五入で小数第 2 位までにし、末尾の 0 は省く。
pub(crate) fn format_bpm_value(bpm: f64) -> String {
    // `{:.2}` は端数がちょうど半分のとき偶数に丸めるので、先に四捨五入する。 `{}` は末尾の 0 を出さない
    let rounded = (bpm * 100.0).round() / 100.0;
    format!("{rounded}")
}

/// BPM の表示 `114 BPM` (数字は `format_bpm_value`)。 `estimated` なら `推定` を付ける。
/// テンポがない (`None`) ときは `— BPM`。
pub fn format_bpm(bpm: Option<f64>, estimated: bool) -> String {
    let Some(bpm) = bpm else {
        return NO_BPM.to_string();
    };
    let value = format_bpm_value(bpm);
    let mark = if estimated { " 推定" } else { "" };
    format!("{value} BPM{mark}")
}

/// 再生位置の表示 `m:ss.mmm`。 フレーム番号 ÷ 出力のサンプルレートの秒を、ミリ秒に四捨五入した整数から作る。
/// 計算は、フレーム番号 × 1000 を整数で求めてから出力のサンプルレートで割り、その商を四捨五入する
/// (小数部がちょうど 0.5 のときは 0 から遠い方)。 分は桁数を固定せず、秒は 2 桁、ミリ秒は 3 桁。
pub fn format_position(frames: u64, rate: u32) -> String {
    let rate = u128::from(rate.max(1));
    // 商の四捨五入 (割り切れない余りが分母の半分以上なら切り上げる。 ちょうど半分は 0 から遠い方)
    let millis = (u128::from(frames) * 1000 * 2 + rate) / (2 * rate);
    format!(
        "{}:{:02}.{:03}",
        millis / 60_000,
        millis / 1000 % 60,
        millis % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(bar: Option<u32>, beat: u32) -> Option<GridPosition> {
        Some(GridPosition { bar, beat })
    }

    #[test]
    fn b8_the_bar_and_beat_text_is_a_dash_without_a_bar_number() {
        assert_eq!(format_bar_beat(position(Some(12), 3)), "12 小節 3 拍");
        assert_eq!(format_bar_beat(position(None, 3)), "—");
        assert_eq!(format_bar_beat(None), "—");
    }

    #[test]
    fn b9_the_bpm_text_rounds_to_two_decimals_and_drops_trailing_zeros() {
        assert_eq!(format_bpm(Some(114.0), false), "114 BPM");
        assert_eq!(format_bpm(Some(113.5), false), "113.5 BPM");
        assert_eq!(format_bpm(Some(113.254), false), "113.25 BPM");
        assert_eq!(format_bpm(Some(120.125), false), "120.13 BPM");
        assert_eq!(format_bpm(Some(119.996), false), "120 BPM");
        assert_eq!(format_bpm(Some(100.0), false), "100 BPM");
    }

    #[test]
    fn b9_the_bpm_text_marks_an_estimated_value() {
        assert_eq!(format_bpm(Some(114.0), true), "114 BPM 推定");
        assert_eq!(format_bpm(None, false), "— BPM");
        assert_eq!(format_bpm(None, true), "— BPM");
    }

    #[test]
    fn the_position_is_zero_at_the_start() {
        assert_eq!(format_position(0, 48000), "0:00.000");
    }

    #[test]
    fn example_from_the_feature_doc() {
        // 出力 48000 Hz で 3132000 フレーム = 65.25 秒
        assert_eq!(format_position(3_132_000, 48000), "1:05.250");
    }

    #[test]
    fn u5_a_fraction_below_half_a_millisecond_rounds_down() {
        // 23 フレーム = 0.479… ミリ秒
        assert_eq!(format_position(23, 48000), "0:00.000");
    }

    #[test]
    fn u5_exactly_half_a_millisecond_rounds_away_from_zero() {
        // 24 フレーム = ちょうど 0.5 ミリ秒
        assert_eq!(format_position(24, 48000), "0:00.001");
    }

    #[test]
    fn u5_just_below_a_minute_boundary_keeps_the_minute() {
        // 2879975 フレーム = 59999.479… ミリ秒
        assert_eq!(format_position(2_879_975, 48000), "0:59.999");
    }

    #[test]
    fn u5_exactly_half_a_millisecond_before_a_minute_rounds_up_into_the_next_minute() {
        // 2879976 フレーム = ちょうど 59999.5 ミリ秒
        assert_eq!(format_position(2_879_976, 48000), "1:00.000");
    }

    #[test]
    fn the_minutes_have_no_fixed_width() {
        // 600 秒 = 10 分
        assert_eq!(format_position(600 * 44100, 44100), "10:00.000");
        // 6000 秒 = 100 分
        assert_eq!(format_position(6000 * 44100, 44100), "100:00.000");
    }

    #[test]
    fn the_seconds_have_two_digits_and_the_milliseconds_three() {
        // 5.007 秒
        assert_eq!(format_position(5007 * 8, 8000), "0:05.007");
    }

    #[test]
    fn a_very_large_frame_count_does_not_overflow() {
        // u64 の最大のフレーム番号でも、掛け算であふれない (384000 Hz の出力)
        assert_eq!(format_position(u64::MAX, 384_000), "800639933754:45.291");
    }
}
