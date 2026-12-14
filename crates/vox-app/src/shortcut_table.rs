//! キーボードのショートカットの表。 キーの割り当てと、それが効く条件、メニューに出す表記を 1 か所に集める。
//! キーの処理 (`handle_shortcuts`) とメニューの項目の表記は、どちらもこの表から作る。
//! モーダルの表示中に効かないことは、表ではなく呼ぶ側 (`handle_shortcuts`) が先に戻ることで保つ。
//! ボーカル編集のキー (`ShortcutScope::VocalEditor` の行) は、呼ぶ側が条件を満たすと判定したときだけ
//! `consume_vocal_editor` で取り出す。 条件を満たさないときは、その行のキーを消費せずに入力に残す。

use eframe::egui;

/// ショートカットで起こす操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    Undo,
    Redo,
    SaveProject,
    PlayPause,
    /// ボーカル編集: 表示対象のトラックの音符をすべて選ぶ。
    SelectAllNotes,
    /// ボーカル編集: 音符の選択を解除する。
    ClearNoteSelection,
    /// ボーカル編集 (↑): 選んだ音符を上へ動かす。 スナップ ON なら次の半音、OFF なら 100 セント。
    RaisePitch,
    /// ボーカル編集 (↓): 選んだ音符を下へ動かす。 スナップ ON なら次の半音、OFF なら 100 セント。
    LowerPitch,
    /// ボーカル編集 (Alt+↑): スナップを反転して上へ動かす。 ON なら 100 セント、OFF なら次の半音。
    RaisePitchInverted,
    /// ボーカル編集 (Alt+↓): スナップを反転して下へ動かす。
    LowerPitchInverted,
    /// ボーカル編集 (Shift+↑): スナップによらず 10 セント上へ動かす。
    RaisePitchFine,
    /// ボーカル編集 (Shift+↓): スナップによらず 10 セント下へ動かす。
    LowerPitchFine,
}

impl ShortcutAction {
    /// すべての操作。 操作を足したら、ここに加える (単体テストが、表の行が 1 つずつあることを確かめる)。
    #[cfg(test)]
    pub const ALL: [ShortcutAction; 12] = [
        ShortcutAction::Undo,
        ShortcutAction::Redo,
        ShortcutAction::SaveProject,
        ShortcutAction::PlayPause,
        ShortcutAction::SelectAllNotes,
        ShortcutAction::ClearNoteSelection,
        ShortcutAction::RaisePitch,
        ShortcutAction::LowerPitch,
        ShortcutAction::RaisePitchInverted,
        ShortcutAction::LowerPitchInverted,
        ShortcutAction::RaisePitchFine,
        ShortcutAction::LowerPitchFine,
    ];

    /// 1 つ以上の音符を選んでいるときだけ効く操作か。
    pub fn needs_note_selection(self) -> bool {
        matches!(
            self,
            ShortcutAction::RaisePitch
                | ShortcutAction::LowerPitch
                | ShortcutAction::RaisePitchInverted
                | ShortcutAction::LowerPitchInverted
                | ShortcutAction::RaisePitchFine
                | ShortcutAction::LowerPitchFine
        )
    }
}

/// 表の行が効く場面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutScope {
    /// どの画面でも効く (モーダルの表示中を除く)。 `ShortcutTable::consume` が取り出す。
    Anywhere,
    /// 下段がボーカル編集のタブで、表示対象があるときだけ効く。 `ShortcutTable::consume_vocal_editor` が、
    /// 呼ぶ側がその条件を満たすと判定したときだけ取り出す (f052〜f056 のキーも、この場面の行にする)。
    VocalEditor,
}

/// 表の 1 行。
#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub action: ShortcutAction,
    /// 完全に一致したときだけ効く (Ctrl+Shift+Z は Ctrl+Z として扱わない)。
    pub modifiers: egui::Modifiers,
    pub key: egui::Key,
    /// 効く場面。
    pub scope: ShortcutScope,
    /// 文字の入力欄にフォーカスがあるときも効くか。
    pub in_text_edit: bool,
    /// `menu_text` が表記を引く行の印。 操作ごとにちょうど 1 行に付ける (Ctrl+Shift+Z の「やり直す」の行は付けない)。
    /// 「編集」メニューに項目のない操作 (Esc の「音符の選択を解除」、矢印キーの音高の操作など) の行にも付き、そのときは画面に出ない。
    pub in_menu: bool,
    /// 繰り返しの押下でも効くか。
    pub repeat: bool,
    /// ポップアップ (メニューなど) が開いているときは、そのポップアップを閉じるキーとして譲り、消費しないか。
    pub yields_to_popup: bool,
}

/// ショートカットの表。
pub struct ShortcutTable;

impl ShortcutTable {
    /// 評価する順に並べた表 (保存、元に戻す、やり直す (Ctrl+Y)、やり直す (Ctrl+Shift+Z)、再生 / 一時停止、すべての音符を選択、音符の選択を解除、
    /// 音高を動かす矢印キー 6 行)。
    pub const ROWS: [Shortcut; 13] = [
        Shortcut {
            action: ShortcutAction::SaveProject,
            modifiers: egui::Modifiers::COMMAND,
            key: egui::Key::S,
            scope: ShortcutScope::Anywhere,
            in_text_edit: true,
            in_menu: true,
            repeat: true,
            yields_to_popup: false,
        },
        Shortcut {
            action: ShortcutAction::Undo,
            modifiers: egui::Modifiers::COMMAND,
            key: egui::Key::Z,
            scope: ShortcutScope::Anywhere,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: false,
        },
        Shortcut {
            action: ShortcutAction::Redo,
            modifiers: egui::Modifiers::COMMAND,
            key: egui::Key::Y,
            scope: ShortcutScope::Anywhere,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: false,
        },
        // Ctrl+Shift+Z も「やり直す」。 メニューには出さない (表記は Ctrl+Y の 1 つ)
        Shortcut {
            action: ShortcutAction::Redo,
            modifiers: egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
            key: egui::Key::Z,
            scope: ShortcutScope::Anywhere,
            in_text_edit: false,
            in_menu: false,
            repeat: true,
            yields_to_popup: false,
        },
        // 押し続けたときの繰り返しの押下では何もしない (フォーカスのあるボタンも押させない)
        Shortcut {
            action: ShortcutAction::PlayPause,
            modifiers: egui::Modifiers::NONE,
            key: egui::Key::Space,
            scope: ShortcutScope::Anywhere,
            in_text_edit: false,
            in_menu: true,
            repeat: false,
            yields_to_popup: false,
        },
        // ボーカル編集のキー。 `consume_vocal_editor` が取り出す
        Shortcut {
            action: ShortcutAction::SelectAllNotes,
            modifiers: egui::Modifiers::COMMAND,
            key: egui::Key::A,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: false,
        },
        // 「編集」メニューに項目はない (`in_menu` は表記を引ける行の印)。 開いているメニューは Esc で閉じる
        Shortcut {
            action: ShortcutAction::ClearNoteSelection,
            modifiers: egui::Modifiers::NONE,
            key: egui::Key::Escape,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: true,
        },
        // 矢印キー: 選んだ音符の音高を動かす (1 つ以上の音符を選んでいるときだけ。 `needs_note_selection`)。
        // 「編集」メニューに項目はない (`in_menu` は表記を引ける行の印)。 開いているメニューの項目を選ぶ矢印キーは譲る
        Shortcut {
            action: ShortcutAction::RaisePitch,
            modifiers: egui::Modifiers::NONE,
            key: egui::Key::ArrowUp,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: true,
        },
        Shortcut {
            action: ShortcutAction::LowerPitch,
            modifiers: egui::Modifiers::NONE,
            key: egui::Key::ArrowDown,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: true,
        },
        Shortcut {
            action: ShortcutAction::RaisePitchInverted,
            modifiers: egui::Modifiers::ALT,
            key: egui::Key::ArrowUp,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: true,
        },
        Shortcut {
            action: ShortcutAction::LowerPitchInverted,
            modifiers: egui::Modifiers::ALT,
            key: egui::Key::ArrowDown,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: true,
        },
        Shortcut {
            action: ShortcutAction::RaisePitchFine,
            modifiers: egui::Modifiers::SHIFT,
            key: egui::Key::ArrowUp,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: true,
        },
        Shortcut {
            action: ShortcutAction::LowerPitchFine,
            modifiers: egui::Modifiers::SHIFT,
            key: egui::Key::ArrowDown,
            scope: ShortcutScope::VocalEditor,
            in_text_edit: false,
            in_menu: true,
            repeat: true,
            yields_to_popup: true,
        },
    ];

    /// メニューに出す表記 ("Ctrl+Z" など)。
    /// OS によって記号に変わる `Context::format_shortcut` は使わず、どの OS でも同じ文字列にする。
    /// メニューに出す行 (`in_menu`) は、操作ごとにちょうど 1 つある。 それは単体テストが守る (行がなければ
    /// panic して気づけるようにする)。
    pub fn menu_text(action: ShortcutAction) -> String {
        let row = Self::ROWS
            .iter()
            .find(|row| row.action == action && row.in_menu)
            .expect("すべての操作にメニューの行がある");
        egui::KeyboardShortcut::new(row.modifiers, row.key)
            .format(&egui::ModifierNames::NAMES, false)
    }

    /// このフレームの入力から、どの画面でも効く行 (`ShortcutScope::Anywhere`) の中で、表の順で最初に当たった操作を
    /// 1 つ取り出して消費する。 ボーカル編集の行は見ない (キーも消費しない)。
    /// `text_edit_focused` が真のときは `in_text_edit` の行だけを見る。
    /// `repeat` が偽の行に当たった繰り返しの押下は、消費するが操作を返さない。
    /// 「元に戻す」が当たったときは、同じフレームの「やり直す」も (2 行とも) 消費する (両方が届いても元に戻すだけを行う)。
    ///
    /// 既知の制限: 1 回の呼び出しで処理するのは 1 つの操作だけである。 1 フレームに複数のショートカット (Space と Ctrl+S など)
    /// が届くと、表の順で最初に当たった 1 つだけを行い、残りは消費せずに入力に残す。 残ったキーは、そのフレームの
    /// 部品 (フォーカスのあるボタンなど) に届き、次のフレームには持ち越されない。 人の操作では、1 フレーム (16 ms ほど)
    /// に 2 つのキーが押されることは、ほとんどない。
    pub fn consume(
        input: &mut egui::InputState,
        text_edit_focused: bool,
    ) -> Option<ShortcutAction> {
        Self::consume_scope(
            input,
            text_edit_focused,
            false,
            true,
            ShortcutScope::Anywhere,
        )
    }

    /// `consume` のボーカル編集の行 (`ShortcutScope::VocalEditor`) の版。 呼ぶ側が、ボーカル編集のキーが効く条件
    /// (下段がボーカル編集のタブで、表示対象があり、文字の入力欄にフォーカスがない) を満たすと判定したときだけ呼ぶ。
    /// 呼ばなければ、その行のキーは消費されずに入力に残る。 `popup_open` が真のときは、`yields_to_popup` の行
    /// (Esc と矢印キー) を見ない (開いているメニューなどを閉じる・選ぶキーとして残す)。 `notes_selected` が偽のときは、
    /// 音符を選んでいるときだけ効く行 (`ShortcutAction::needs_note_selection`。 矢印キー) を見ない (キーを入力に残す)。
    pub fn consume_vocal_editor(
        input: &mut egui::InputState,
        text_edit_focused: bool,
        popup_open: bool,
        notes_selected: bool,
    ) -> Option<ShortcutAction> {
        Self::consume_scope(
            input,
            text_edit_focused,
            popup_open,
            notes_selected,
            ShortcutScope::VocalEditor,
        )
    }

    /// `scope` の行だけを見て、`consume` と同じ規則で取り出す。
    fn consume_scope(
        input: &mut egui::InputState,
        text_edit_focused: bool,
        popup_open: bool,
        notes_selected: bool,
        scope: ShortcutScope,
    ) -> Option<ShortcutAction> {
        let (matched, repeated) = Self::ROWS
            .iter()
            .filter(|row| row.scope == scope)
            .filter(|row| row.in_text_edit || !text_edit_focused)
            .filter(|row| !(row.yields_to_popup && popup_open))
            .filter(|row| notes_selected || !row.action.needs_note_selection())
            .find_map(|row| Some((row, consume_exact(input, row.modifiers, row.key)?)))?;
        if repeated && !matched.repeat {
            return None;
        }
        if matched.action == ShortcutAction::Undo {
            for redo in Self::ROWS
                .iter()
                .filter(|row| row.action == ShortcutAction::Redo)
            {
                consume_exact(input, redo.modifiers, redo.key);
            }
        }
        Some(matched.action)
    }
}

/// `modifiers` と `key` のキー押下を、修飾キーの完全一致で 1 つ取り出す。 `InputState::consume_key` は余分な
/// Shift を無視するため、Ctrl+Shift+Z を Ctrl+Z として扱ってしまう。 取り出したら、それが繰り返しの押下かを返す。
fn consume_exact(
    input: &mut egui::InputState,
    modifiers: egui::Modifiers,
    key: egui::Key,
) -> Option<bool> {
    let found = input.events.iter().position(|event| {
        matches!(
            event,
            egui::Event::Key { key: pressed, pressed: true, modifiers: held, .. }
                if *pressed == key && held.matches_exact(modifiers)
        )
    });
    let index = found?;
    let removed = input.events.remove(index);
    Some(matches!(removed, egui::Event::Key { repeat: true, .. }))
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, InputState, Key, Modifiers};

    use super::{ShortcutAction, ShortcutScope, ShortcutTable};

    const CTRL: Modifiers = Modifiers {
        alt: false,
        ctrl: true,
        shift: false,
        mac_cmd: false,
        command: true,
    };
    const CTRL_SHIFT: Modifiers = Modifiers {
        alt: false,
        ctrl: true,
        shift: true,
        mac_cmd: false,
        command: true,
    };
    const ALT: Modifiers = Modifiers {
        alt: true,
        ctrl: false,
        shift: false,
        mac_cmd: false,
        command: false,
    };
    const SHIFT: Modifiers = Modifiers {
        alt: false,
        ctrl: false,
        shift: true,
        mac_cmd: false,
        command: false,
    };

    fn key_press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn input_with(events: Vec<Event>) -> InputState {
        let mut input = InputState::default();
        input.events = events;
        input
    }

    fn consume_one(
        key: Key,
        modifiers: Modifiers,
        text_edit_focused: bool,
    ) -> Option<ShortcutAction> {
        let mut input = input_with(vec![key_press(key, modifiers)]);
        ShortcutTable::consume(&mut input, text_edit_focused)
    }

    #[test]
    fn g8_menu_texts() {
        assert_eq!(ShortcutTable::menu_text(ShortcutAction::Undo), "Ctrl+Z");
        assert_eq!(ShortcutTable::menu_text(ShortcutAction::Redo), "Ctrl+Y");
        assert_eq!(
            ShortcutTable::menu_text(ShortcutAction::SaveProject),
            "Ctrl+S"
        );
    }

    #[test]
    fn menu_texts_include_space() {
        assert_eq!(ShortcutTable::menu_text(ShortcutAction::PlayPause), "Space");
        // Ctrl+Shift+Z の行はメニューに出さない
        assert_eq!(ShortcutTable::menu_text(ShortcutAction::Redo), "Ctrl+Y");
    }

    #[test]
    fn b11_ctrl_shift_z_redoes_and_ctrl_shift_y_does_nothing() {
        assert_eq!(
            consume_one(Key::Z, CTRL_SHIFT, false),
            Some(ShortcutAction::Redo)
        );
        assert_eq!(consume_one(Key::Y, CTRL_SHIFT, false), None);
        assert_eq!(consume_one(Key::Z, CTRL_SHIFT, true), None); // 入力欄のフォーカス
    }

    #[test]
    fn b11_ctrl_shift_z_in_text_edit_is_not_consumed() {
        let mut input = input_with(vec![key_press(Key::Z, CTRL_SHIFT)]);
        assert_eq!(ShortcutTable::consume(&mut input, true), None);
        assert_eq!(input.events.len(), 1);
    }

    #[test]
    fn b10_space_plays_or_pauses_only_without_modifiers() {
        assert_eq!(
            consume_one(Key::Space, Modifiers::NONE, false),
            Some(ShortcutAction::PlayPause)
        );
        assert_eq!(consume_one(Key::Space, SHIFT, false), None);
        assert_eq!(consume_one(Key::Space, CTRL, false), None);
        // 入力欄のフォーカス: 消費もしない
        let mut input = input_with(vec![key_press(Key::Space, Modifiers::NONE)]);
        assert_eq!(ShortcutTable::consume(&mut input, true), None);
        assert_eq!(input.events.len(), 1);
    }

    #[test]
    fn b10_repeated_space_is_consumed_without_an_action() {
        let mut input = input_with(vec![Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        }]);
        assert_eq!(ShortcutTable::consume(&mut input, false), None);
        assert!(input.events.is_empty(), "繰り返しの押下も消費する");
    }

    #[test]
    fn all_lists_every_action_once() {
        let number = |action: ShortcutAction| match action {
            ShortcutAction::Undo => 0,
            ShortcutAction::Redo => 1,
            ShortcutAction::SaveProject => 2,
            ShortcutAction::PlayPause => 3,
            ShortcutAction::SelectAllNotes => 4,
            ShortcutAction::ClearNoteSelection => 5,
            ShortcutAction::RaisePitch => 6,
            ShortcutAction::LowerPitch => 7,
            ShortcutAction::RaisePitchInverted => 8,
            ShortcutAction::LowerPitchInverted => 9,
            ShortcutAction::RaisePitchFine => 10,
            ShortcutAction::LowerPitchFine => 11,
        };
        let mut numbers = ShortcutAction::ALL.map(number);
        numbers.sort_unstable();
        assert_eq!(numbers, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    }

    /// メニューの表記に使う行 (`in_menu`) が、操作ごとにちょうど 1 つあること (やり直すは 2 行のうち 1 行だけ)。
    #[test]
    fn every_action_has_exactly_one_menu_row() {
        for action in ShortcutAction::ALL {
            let rows = ShortcutTable::ROWS
                .iter()
                .filter(|row| row.action == action && row.in_menu)
                .count();
            assert_eq!(rows, 1, "{action:?} のメニューの行");
        }
    }

    #[test]
    fn g7_consume_matches_modifiers_exactly() {
        assert_eq!(consume_one(Key::Z, CTRL, false), Some(ShortcutAction::Undo));
        assert_eq!(consume_one(Key::Y, CTRL, false), Some(ShortcutAction::Redo));
        assert_eq!(
            consume_one(Key::S, CTRL, false),
            Some(ShortcutAction::SaveProject)
        );
        assert_eq!(
            consume_one(Key::Z, CTRL_SHIFT, false),
            Some(ShortcutAction::Redo)
        );
        assert_eq!(consume_one(Key::Y, CTRL_SHIFT, false), None);
        assert_eq!(consume_one(Key::Z, SHIFT, false), None);
        assert_eq!(consume_one(Key::Z, Modifiers::NONE, false), None);
        assert_eq!(consume_one(Key::S, CTRL_SHIFT, false), None);
        assert_eq!(consume_one(Key::S, SHIFT, false), None);
    }

    #[test]
    fn consume_ignores_key_releases() {
        let mut input = input_with(vec![Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: CTRL,
        }]);
        assert_eq!(ShortcutTable::consume(&mut input, false), None);
        assert_eq!(input.events.len(), 1);
    }

    #[test]
    fn g7_text_edit_focus_keeps_only_save() {
        assert_eq!(consume_one(Key::Z, CTRL, true), None);
        assert_eq!(consume_one(Key::Y, CTRL, true), None);
        assert_eq!(
            consume_one(Key::S, CTRL, true),
            Some(ShortcutAction::SaveProject)
        );
        // 入力欄の中の取り消しに任せるため、Ctrl+Z の出来事は残る
        let mut input = input_with(vec![key_press(Key::Z, CTRL)]);
        ShortcutTable::consume(&mut input, true);
        assert_eq!(input.events.len(), 1);
    }

    #[test]
    fn consume_takes_save_first_and_leaves_the_rest() {
        let mut input = input_with(vec![key_press(Key::Z, CTRL), key_press(Key::S, CTRL)]);
        assert_eq!(
            ShortcutTable::consume(&mut input, false),
            Some(ShortcutAction::SaveProject)
        );
        assert_eq!(input.events.len(), 1);
        assert!(matches!(input.events[0], Event::Key { key: Key::Z, .. }));
    }

    #[test]
    fn consume_takes_one_save_per_call() {
        let mut input = input_with(vec![key_press(Key::S, CTRL), key_press(Key::S, CTRL)]);
        assert_eq!(
            ShortcutTable::consume(&mut input, false),
            Some(ShortcutAction::SaveProject)
        );
        assert_eq!(input.events.len(), 1);
    }

    #[test]
    fn consume_takes_both_when_undo_and_redo_arrive_together() {
        for events in [
            vec![key_press(Key::Z, CTRL), key_press(Key::Y, CTRL)],
            vec![key_press(Key::Y, CTRL), key_press(Key::Z, CTRL)],
        ] {
            let mut input = input_with(events);
            assert_eq!(
                ShortcutTable::consume(&mut input, false),
                Some(ShortcutAction::Undo)
            );
            assert!(input.events.is_empty(), "Ctrl+Y も消費する");
        }
    }

    #[test]
    fn consume_takes_both_redo_rows_when_undo_arrives_with_them() {
        let mut input = input_with(vec![
            key_press(Key::Z, CTRL),
            key_press(Key::Y, CTRL),
            key_press(Key::Z, CTRL_SHIFT),
        ]);
        assert_eq!(
            ShortcutTable::consume(&mut input, false),
            Some(ShortcutAction::Undo)
        );
        assert!(input.events.is_empty(), "Ctrl+Y と Ctrl+Shift+Z も消費する");
    }

    #[test]
    fn consume_takes_only_redo_when_it_arrives_alone() {
        let mut input = input_with(vec![key_press(Key::Y, CTRL), key_press(Key::A, CTRL)]);
        assert_eq!(
            ShortcutTable::consume(&mut input, false),
            Some(ShortcutAction::Redo)
        );
        assert_eq!(input.events.len(), 1);
    }

    // ---- ボーカル編集のキー (Ctrl+A・Esc) ----

    fn consume_vocal(
        key: Key,
        modifiers: Modifiers,
        text_edit_focused: bool,
        popup_open: bool,
    ) -> Option<ShortcutAction> {
        let mut input = input_with(vec![key_press(key, modifiers)]);
        ShortcutTable::consume_vocal_editor(&mut input, text_edit_focused, popup_open, true)
    }

    #[test]
    fn ns6_menu_text_of_select_all_notes_is_ctrl_a() {
        assert_eq!(
            ShortcutTable::menu_text(ShortcutAction::SelectAllNotes),
            "Ctrl+A"
        );
    }

    #[test]
    fn ns6_consume_vocal_editor_matches_ctrl_a_and_escape_exactly() {
        assert_eq!(
            consume_vocal(Key::A, CTRL, false, false),
            Some(ShortcutAction::SelectAllNotes)
        );
        assert_eq!(
            consume_vocal(Key::Escape, Modifiers::NONE, false, false),
            Some(ShortcutAction::ClearNoteSelection)
        );
        // 余分な修飾キー、足りない修飾キーでは当たらない
        assert_eq!(consume_vocal(Key::A, CTRL_SHIFT, false, false), None);
        assert_eq!(consume_vocal(Key::A, SHIFT, false, false), None);
        assert_eq!(consume_vocal(Key::A, Modifiers::NONE, false, false), None);
        assert_eq!(consume_vocal(Key::Escape, CTRL, false, false), None);
        assert_eq!(consume_vocal(Key::Escape, SHIFT, false, false), None);
    }

    #[test]
    fn ns6_the_vocal_editor_keys_are_not_taken_by_consume() {
        // 呼ぶ側の条件の判定をしない `consume` は、ボーカル編集の行のキーを消費せずに残す
        for (key, modifiers) in [(Key::A, CTRL), (Key::Escape, Modifiers::NONE)] {
            let mut input = input_with(vec![key_press(key, modifiers)]);
            assert_eq!(ShortcutTable::consume(&mut input, false), None);
            assert_eq!(input.events.len(), 1, "{key:?}");
        }
    }

    #[test]
    fn ns6_consume_vocal_editor_ignores_the_other_rows_and_text_edit_focus() {
        // ボーカル編集の行ではないキーは、見ない (残る)
        let mut input = input_with(vec![
            key_press(Key::S, CTRL),
            key_press(Key::Space, Modifiers::NONE),
        ]);
        assert_eq!(
            ShortcutTable::consume_vocal_editor(&mut input, false, false, true),
            None
        );
        assert_eq!(input.events.len(), 2);
        // 文字の入力欄にフォーカスがあるときは、2 つとも消費せずに残す
        for (key, modifiers) in [(Key::A, CTRL), (Key::Escape, Modifiers::NONE)] {
            let mut input = input_with(vec![key_press(key, modifiers)]);
            assert_eq!(
                ShortcutTable::consume_vocal_editor(&mut input, true, false, true),
                None
            );
            assert_eq!(input.events.len(), 1, "{key:?}");
        }
    }

    #[test]
    fn ns5_escape_yields_to_an_open_popup_but_ctrl_a_does_not() {
        // ポップアップが開いているとき、Esc は消費せずに残す (メニューを閉じるキーとして)
        let mut input = input_with(vec![key_press(Key::Escape, Modifiers::NONE)]);
        assert_eq!(
            ShortcutTable::consume_vocal_editor(&mut input, false, true, true),
            None
        );
        assert_eq!(input.events.len(), 1);
        assert_eq!(
            consume_vocal(Key::A, CTRL, false, true),
            Some(ShortcutAction::SelectAllNotes)
        );
    }

    #[test]
    fn ns6_consume_vocal_editor_takes_one_key_and_leaves_the_rest() {
        let mut input = input_with(vec![
            key_press(Key::Escape, Modifiers::NONE),
            key_press(Key::A, CTRL),
        ]);
        // 表の順 (Ctrl+A が先)
        assert_eq!(
            ShortcutTable::consume_vocal_editor(&mut input, false, false, true),
            Some(ShortcutAction::SelectAllNotes)
        );
        assert_eq!(input.events.len(), 1);
        assert!(matches!(
            input.events[0],
            Event::Key {
                key: Key::Escape,
                ..
            }
        ));
    }

    #[test]
    fn the_vocal_editor_rows_are_select_all_escape_and_the_pitch_arrows() {
        let vocal: Vec<ShortcutAction> = ShortcutTable::ROWS
            .iter()
            .filter(|row| row.scope == ShortcutScope::VocalEditor)
            .map(|row| row.action)
            .collect();
        assert_eq!(
            vocal,
            [
                ShortcutAction::SelectAllNotes,
                ShortcutAction::ClearNoteSelection,
                ShortcutAction::RaisePitch,
                ShortcutAction::LowerPitch,
                ShortcutAction::RaisePitchInverted,
                ShortcutAction::LowerPitchInverted,
                ShortcutAction::RaisePitchFine,
                ShortcutAction::LowerPitchFine,
            ]
        );
    }

    // ---- f052 PM7: 矢印キー ----

    fn consume_arrow(
        key: Key,
        modifiers: Modifiers,
        popup_open: bool,
        notes_selected: bool,
    ) -> (Option<ShortcutAction>, usize) {
        let mut input = input_with(vec![key_press(key, modifiers)]);
        let action =
            ShortcutTable::consume_vocal_editor(&mut input, false, popup_open, notes_selected);
        (action, input.events.len())
    }

    #[test]
    fn pm7_the_arrow_keys_map_to_the_six_pitch_actions_by_exact_modifiers() {
        let cases = [
            (Key::ArrowUp, Modifiers::NONE, ShortcutAction::RaisePitch),
            (Key::ArrowDown, Modifiers::NONE, ShortcutAction::LowerPitch),
            (Key::ArrowUp, ALT, ShortcutAction::RaisePitchInverted),
            (Key::ArrowDown, ALT, ShortcutAction::LowerPitchInverted),
            (Key::ArrowUp, SHIFT, ShortcutAction::RaisePitchFine),
            (Key::ArrowDown, SHIFT, ShortcutAction::LowerPitchFine),
        ];
        for (key, modifiers, expected) in cases {
            assert_eq!(
                consume_arrow(key, modifiers, false, true),
                (Some(expected), 0),
                "{key:?} {modifiers:?}"
            );
        }
        // 割り当てない組み合わせは当たらず、キーが残る
        let alt_shift = ALT.plus(SHIFT);
        for (key, modifiers) in [
            (Key::ArrowUp, alt_shift),
            (Key::ArrowDown, alt_shift),
            (Key::ArrowUp, CTRL),
            (Key::ArrowDown, CTRL_SHIFT),
            (Key::ArrowLeft, Modifiers::NONE),
            (Key::ArrowRight, SHIFT),
        ] {
            assert_eq!(
                consume_arrow(key, modifiers, false, true),
                (None, 1),
                "{key:?} {modifiers:?}"
            );
        }
    }

    #[test]
    fn pm7_the_arrow_rows_have_the_documented_attributes() {
        for action in [
            ShortcutAction::RaisePitch,
            ShortcutAction::LowerPitch,
            ShortcutAction::RaisePitchInverted,
            ShortcutAction::LowerPitchInverted,
            ShortcutAction::RaisePitchFine,
            ShortcutAction::LowerPitchFine,
        ] {
            let rows: Vec<_> = ShortcutTable::ROWS
                .iter()
                .filter(|row| row.action == action)
                .collect();
            assert_eq!(rows.len(), 1, "{action:?}");
            let row = rows[0];
            assert_eq!(row.scope, ShortcutScope::VocalEditor, "{action:?}");
            assert!(!row.in_text_edit, "{action:?}");
            assert!(row.in_menu, "{action:?}");
            assert!(row.repeat, "{action:?}");
            assert!(row.yields_to_popup, "{action:?}");
            assert!(action.needs_note_selection(), "{action:?}");
        }
        // 選択を要るのは矢印キーだけ (Ctrl+A と Esc は、選択がなくても効く)
        assert!(!ShortcutAction::SelectAllNotes.needs_note_selection());
        assert!(!ShortcutAction::ClearNoteSelection.needs_note_selection());
    }

    #[test]
    fn pm7_the_arrow_keys_are_left_in_the_input_without_a_note_selection() {
        for (key, modifiers) in [
            (Key::ArrowUp, Modifiers::NONE),
            (Key::ArrowDown, ALT),
            (Key::ArrowUp, SHIFT),
        ] {
            assert_eq!(
                consume_arrow(key, modifiers, false, false),
                (None, 1),
                "{key:?} {modifiers:?}"
            );
        }
        // Ctrl+A と Esc は、選択がなくても取り出す
        assert_eq!(
            consume_arrow(Key::A, CTRL, false, false),
            (Some(ShortcutAction::SelectAllNotes), 0)
        );
        assert_eq!(
            consume_arrow(Key::Escape, Modifiers::NONE, false, false),
            (Some(ShortcutAction::ClearNoteSelection), 0)
        );
    }

    #[test]
    fn pm7_the_arrow_keys_yield_to_an_open_popup_and_a_text_edit() {
        // 開いているメニューの項目の選び方に使えるよう、ポップアップが開いているときは残す
        assert_eq!(
            consume_arrow(Key::ArrowUp, Modifiers::NONE, true, true),
            (None, 1)
        );
        // 文字の入力欄にフォーカスがあるときも残す
        let mut input = input_with(vec![key_press(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(
            ShortcutTable::consume_vocal_editor(&mut input, true, false, true),
            None
        );
        assert_eq!(input.events.len(), 1);
        // どの画面でも効く行には、矢印キーはない
        let mut input = input_with(vec![key_press(Key::ArrowUp, Modifiers::NONE)]);
        assert_eq!(ShortcutTable::consume(&mut input, false), None);
        assert_eq!(input.events.len(), 1);
    }
}
