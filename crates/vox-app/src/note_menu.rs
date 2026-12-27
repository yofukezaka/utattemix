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
//! 「ここで分割」「結合」「無音にする」の右端には、選べないときもキーを出す (ほかの項目には出さない)。
//!
//! 項目のない区切りは描かない (`Groups`)。 開く・閉じる・位置は呼ぶ側 (`VoxApp::show_note_menu`) が持ち、ここは中身だけを描く。

use eframe::egui::Ui;

use crate::availability::Availability;
use crate::shortcut_table::{ShortcutAction, ShortcutTable};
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

/// メニューを描くために呼ぶ側が決める、項目ごとの押せるかどうかと理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteMenuState {
    /// 「後ろのつながった音符も選ぶ」。 選んだ音符の後ろに、選択に加える音符があれば押せる。
    pub select_connected: Availability,
    /// 「タイミングを元に戻す」。 選んだ音符のどれかが開始位置と長さの手の値 (`timing.manual`) を持てば押せる。
    pub reset_timing: Availability,
    /// 「音高を元に戻す」。 選んだ音符のどれかが手動の中心音高 (`center.manual`) を持てば押せる。
    pub reset_pitch: Availability,
    /// 「描いたカーブを消す」。 選んだ音符のどれかが描いたカーブ (`curve_override`) を持てば押せる。
    pub clear_curves: Availability,
    /// 「ここで分割」。 メニューを開いた位置で音符を分割できれば押せる。
    pub split: Availability,
    /// 「結合」。 選んだ音符を結合できれば押せる。
    pub merge: Availability,
    /// 「無音にする」。 選んだ音符のどれかが無音でなければ押せる。
    pub mute: Availability,
    /// 「無音を解除」。 選んだ音符のどれかが無音なら押せる。
    pub unmute: Availability,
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

/// 項目の右端に出す、`action` のキーの表記。
fn key_text(action: ShortcutAction) -> Option<String> {
    Some(ShortcutTable::menu_text(action))
}

/// メニューの中身を描く。 押された項目があれば返す (押された項目は、メニューを閉じる)。
pub fn show(ui: &mut Ui, state: NoteMenuState) -> Option<NoteMenuAction> {
    let mut groups = Groups::new();
    let mut action = None;

    // 1. 「ここで分割」「結合」
    groups.begin_group();
    groups.before_item(ui);
    let split_key = key_text(ShortcutAction::SplitNoteAtPointer);
    if menu_items::item(ui, "ここで分割", state.split, split_key) {
        action = Some(NoteMenuAction::SplitHere);
    }
    groups.before_item(ui);
    let merge_key = key_text(ShortcutAction::MergeSelectedNotes);
    if menu_items::item(ui, "結合", state.merge, merge_key) {
        action = Some(NoteMenuAction::Merge);
    }

    // 3. 「後ろのつながった音符も選ぶ」
    groups.begin_group();
    groups.before_item(ui);
    if menu_items::item(
        ui,
        "後ろのつながった音符も選ぶ",
        state.select_connected,
        None,
    ) {
        action = Some(NoteMenuAction::SelectConnected);
    }

    // 5. 「音高を元に戻す」「タイミングを元に戻す」「描いたカーブを消す」
    groups.begin_group();
    groups.before_item(ui);
    if menu_items::item(ui, "音高を元に戻す", state.reset_pitch, None) {
        action = Some(NoteMenuAction::ResetPitch);
    }
    groups.before_item(ui);
    if menu_items::item(ui, "タイミングを元に戻す", state.reset_timing, None) {
        action = Some(NoteMenuAction::ResetTiming);
    }
    groups.before_item(ui);
    if menu_items::item(ui, "描いたカーブを消す", state.clear_curves, None) {
        action = Some(NoteMenuAction::ClearCurves);
    }

    // 7. 「無音にする」「無音を解除」
    groups.begin_group();
    groups.before_item(ui);
    let mute_key = key_text(ShortcutAction::MuteSelectedNotes);
    if menu_items::item(ui, "無音にする", state.mute, mute_key) {
        action = Some(NoteMenuAction::Mute);
    }
    groups.before_item(ui);
    if menu_items::item(ui, "無音を解除", state.unmute, None) {
        action = Some(NoteMenuAction::Unmute);
    }

    action
}
