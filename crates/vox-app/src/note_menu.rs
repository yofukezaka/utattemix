//! 音符の右クリックのメニューの中身。 項目の並びは feature doc f052 の `### 右クリックメニュー` の順:
//!
//! 1. 「ここで分割」「結合」 (f053)
//! 2. 区切り
//! 3. 「音高を元に戻す」 (本 feature)、「描いたカーブを消す」 (f055)
//! 4. 区切り
//! 5. 「無音にする」「無音を解除」 (f053)
//!
//! 項目のない区切りは描かない (`Groups`)。 f053・f055 は、`show` の中の該当する番号の組に項目を足す。 開く・閉じる・
//! 位置は呼ぶ側 (`VoxApp::show_note_menu`) が持ち、ここは中身だけを描く。

use eframe::egui::Ui;

use crate::menu_items;

/// メニューの項目を押した結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteMenuAction {
    /// 「音高を元に戻す」: 選んだ音符すべての手動の中心音高を消す。
    ResetPitch,
}

/// メニューを描くために呼ぶ側が決める、項目の有効・無効。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteMenuState {
    /// 選んだ音符のどれかが手動の中心音高 (`center.manual`) を持つか (「音高を元に戻す」の有効)。
    pub can_reset_pitch: bool,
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
            ui.separator();
            self.pending_separator = false;
        }
        self.drawn_any = true;
    }
}

/// メニューの中身を描く。 押された項目があれば返す (押された項目は、メニューを閉じる)。
pub fn show(ui: &mut Ui, state: NoteMenuState) -> Option<NoteMenuAction> {
    let mut groups = Groups::new();
    let mut action = None;

    // 3. 「音高を元に戻す」 (f055 は「描いたカーブを消す」をここに足す)
    groups.begin_group();
    groups.before_item(ui);
    if menu_items::item(ui, "音高を元に戻す", state.can_reset_pitch, None) {
        action = Some(NoteMenuAction::ResetPitch);
    }

    action
}
