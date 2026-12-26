//! 音符の右クリックのメニューの中身。 項目の並びは feature doc `2026-12-22-f122-timing-keys-and-menu.md` の
//! `### 音符のメニュー` の順:
//!
//! 1. 「ここで分割」「結合」 (f053)
//! 2. 区切り
//! 3. 「後ろのつながった音符も選ぶ」 (f122)
//! 4. 区切り
//! 5. 「音高を元に戻す」 (f052)、「タイミングを元に戻す」 (f122)、「描いたカーブを消す」 (f055)
//! 6. 区切り
//! 7. 「無音にする」「無音を解除」 (f053)
//!
//! 項目のない区切りは描かない (`Groups`)。 開く・閉じる・位置は呼ぶ側 (`VoxApp::show_note_menu`) が持ち、ここは中身だけを描く。

use eframe::egui::Ui;

use crate::{menu_items, menu_style};

/// メニューの項目を押した結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteMenuAction {
    /// 「後ろのつながった音符も選ぶ」: 選んだ音符の後ろにつながった音符を選択に加える。
    SelectConnected,
    /// 「音高を元に戻す」: 選んだ音符すべての手動の中心音高を消す。
    ResetPitch,
    /// 「タイミングを元に戻す」: 選んだ音符すべての開始位置と長さの手の値を消す。
    ResetTiming,
    /// 「描いたカーブを消す」: 選んだ音符すべての描いたカーブ (`curve_override`) を消す。
    ClearCurves,
    /// 「ここで分割」: メニューを開いた位置で音符を分割する。
    SplitHere,
    /// 「結合」: 選んだ音符のうち、接して並ぶ列を 1 つにまとめる。
    Merge,
    /// 「無音にする」: 選んだ音符を無音にする。
    Mute,
    /// 「無音を解除」: 選んだ音符の無音を解除する。
    Unmute,
}

/// メニューを描くために呼ぶ側が決める、項目の有効・無効。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteMenuState {
    /// 選んだ音符の後ろに、選択に加える音符があるか (「後ろのつながった音符も選ぶ」の有効)。
    pub can_select_connected: bool,
    /// 選んだ音符のどれかが開始位置と長さの手の値 (`timing.manual`) を持つか (「タイミングを元に戻す」の有効)。
    pub can_reset_timing: bool,
    /// 選んだ音符のどれかが手動の中心音高 (`center.manual`) を持つか (「音高を元に戻す」の有効)。
    pub can_reset_pitch: bool,
    /// 選んだ音符のどれかが描いたカーブ (`curve_override`) を持つか (「描いたカーブを消す」の有効)。
    pub can_clear_curves: bool,
    /// メニューを開いた位置で音符を分割できるか (「ここで分割」の有効)。
    pub can_split: bool,
    /// 選んだ音符を結合できるか (「結合」の有効)。
    pub can_merge: bool,
    /// 「結合」が無効な理由の、ホバーの文。 理由を出さないときは `None`。
    pub merge_refusal: Option<&'static str>,
    /// 選んだ音符のどれかが無音でないか (「無音にする」の有効)。
    pub can_mute: bool,
    /// 選んだ音符のどれかが無音か (「無音を解除」の有効)。
    pub can_unmute: bool,
}

/// 組の間の区切りを描く。 項目を描いた組のあとに、次の項目を描く前にだけ区切りを引く (項目のない組の前後には引かない)。
struct Groups {
    drawn_any: bool,
    pending_separator: bool,
}

impl Groups {
    fn new() -> Self {
        Self {
            drawn_any: false,
            pending_separator: false,
        }
    }

    /// 次の組を始める。 前の組に項目があれば、その組の項目を描く前に区切りを引く。
    fn begin_group(&mut self) {
        self.pending_separator = self.drawn_any;
    }

    /// 組の項目を 1 つ描く前に呼ぶ。 必要なら区切りを引く。
    fn before_item(&mut self, ui: &mut Ui) {
        if self.pending_separator {
            menu_style::separator(ui);
            self.pending_separator = false;
        }
        self.drawn_any = true;
    }
}

/// メニューの中身を描く。 押された項目があれば返す (押された項目は、メニューを閉じる)。
pub fn show(ui: &mut Ui, state: NoteMenuState) -> Option<NoteMenuAction> {
    let mut groups = Groups::new();
    let mut action = None;

    // 1. 「ここで分割」「結合」
    groups.begin_group();
    groups.before_item(ui);
    if menu_items::item(ui, "ここで分割", state.can_split, None) {
        action = Some(NoteMenuAction::SplitHere);
    }
    groups.before_item(ui);
    if menu_items::item_with_hint(ui, "結合", state.can_merge, None, state.merge_refusal) {
        action = Some(NoteMenuAction::Merge);
    }

    // 3. 「後ろのつながった音符も選ぶ」
    groups.begin_group();
    groups.before_item(ui);
    if menu_items::item(
        ui,
        "後ろのつながった音符も選ぶ",
        state.can_select_connected,
        None,
    ) {
        action = Some(NoteMenuAction::SelectConnected);
    }

    // 5. 「音高を元に戻す」「タイミングを元に戻す」「描いたカーブを消す」
    groups.begin_group();
    groups.before_item(ui);
    if menu_items::item(ui, "音高を元に戻す", state.can_reset_pitch, None) {
        action = Some(NoteMenuAction::ResetPitch);
    }
    groups.before_item(ui);
    if menu_items::item(ui, "タイミングを元に戻す", state.can_reset_timing, None) {
        action = Some(NoteMenuAction::ResetTiming);
    }
    groups.before_item(ui);
    if menu_items::item(ui, "描いたカーブを消す", state.can_clear_curves, None) {
        action = Some(NoteMenuAction::ClearCurves);
    }

    // 7. 「無音にする」「無音を解除」
    groups.begin_group();
    groups.before_item(ui);
    if menu_items::item(ui, "無音にする", state.can_mute, None) {
        action = Some(NoteMenuAction::Mute);
    }
    groups.before_item(ui);
    if menu_items::item(ui, "無音を解除", state.can_unmute, None) {
        action = Some(NoteMenuAction::Unmute);
    }

    action
}
