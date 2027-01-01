//! ガイドの ②-1 の、原曲とのキーの差の行で押されたものの実行 (f231 の `#### 操作`)。

use vox_core::Command;

use super::VoxApp;
use crate::guide_key_difference::KeyDifferencePress;

impl VoxApp {
    /// 閉じる処理の最中と、トランザクション (ドラッグ) の最中は何もしない。 入力中の欄があれば先に確定して、欄の値と
    /// キーの差を別々の履歴にする。 `−` と `＋` は、確定の後の有効な値 (なければ 0) から半音 1 つ変えた値を、手の値にする。
    pub(crate) fn press_key_difference(&mut self, press: KeyDifferencePress) {
        if self.flow.closing || self.session.in_transaction() {
            return;
        }
        self.commit_pending_input();
        let current = self
            .session
            .effective_transpose()
            .map_or(0, |value| value.semitones().get());
        let command = match press {
            KeyDifferencePress::Down => Command::SetTransposeSemitones {
                semitones: current - 1,
            },
            KeyDifferencePress::Up => Command::SetTransposeSemitones {
                semitones: current + 1,
            },
            KeyDifferencePress::Reset => Command::ResetTransposeSemitones,
        };
        self.session.apply(command);
    }
}
