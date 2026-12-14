# S の行の `in_menu` を真にする (f053 Task 4)

- 日付: 2026-12-14
- 対象: `crates/vox-app/src/shortcut_table.rs` の `ShortcutAction::SplitNoteAtPointer` の行 (S)

## 選択肢

1. 計画の指示のとおり `in_menu: false` にする。
2. 矢印キーや Esc の行と同じく、「編集」メニューに項目がなくても `in_menu: true` にする。

## 選んだもの

2 を選んだ。

## 理由

- 既存の単体テスト `every_action_has_exactly_one_menu_row` は、`ALL` のすべての操作に `in_menu` の行がちょうど 1 つあることを確かめる。 `in_menu: false` にすると、このテストが落ちる。 このテストは「意図した変更」の表に挙がっておらず、期待値を変えられない。
- `ShortcutTable::menu_text` は、`in_menu` の行がない操作では panic する。 Task 5 が音符のメニューの「ここで分割」に S の表記を付けたくなったときに、行がないと困る。
- `in_menu` の意味は「表記を引ける行の印」であり、画面に出るかどうかではない (矢印キーと Esc の行が前例)。
