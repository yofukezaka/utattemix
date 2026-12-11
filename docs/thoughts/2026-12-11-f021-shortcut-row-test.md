# f021 のショートカットの表のテストの書き換えと、feature doc の表への追記

- 日付: 2026-12-11
- 対象: Issue #40 (f021)。 `shortcut_table.rs` の `every_action_has_exactly_one_row` (f017) と、f017 のつまみのドラッグのテスト 3 件

## 課題 1: `every_action_has_exactly_one_row`

f021 は Ctrl+Shift+Z を「やり直す」の 2 つ目の行として表に足す。 このため「操作ごとに行が 1 つ」は成り立たなくなる。 feature doc の `### Phase 1 からの意図した変更` はこのテストを挙げていない。

### 選択肢

1. テストを「操作ごとにメニューに出す行が 1 つ」(`every_action_has_exactly_one_menu_row`) に変える。 期待値 `1` は変えない
2. Ctrl+Shift+Z を表の外で処理し、テストを変えない

### 選んだもの

1 を選ぶ。 f017 のテストの意図は、メニューの表記と割り当てが 1 か所にそろうことである。 メニューに出す行に限れば意図は変わらない。 2 は ShortcutTable にキーの割り当てを集めるという glossary の定義に反する。

## 課題 2: feature doc の表への追記

最終レビューは、課題 1 のテストと f017 のつまみのドラッグの 3 件 ([2026-12-11-f021-thumb-drag-tests.md](2026-12-11-f021-thumb-drag-tests.md)) を、feature doc の `### Phase 1 からの意図した変更` の表に追記することを Minor として推奨した。

### 選択肢

1. この PR で feature doc を直す
2. 判断記録だけを残し、feature doc は直さない

### 選んだもの

2 を選ぶ。 実装ステージの worktree で feature doc の意味を変える修正は、規約上 `spec-writer` と doc 修正の経路に限られる。 表の漏れは (A)〜(D) を変えず、判断記録から辿れる。 誤りだった場合の代償は、後で表に 4 件を追記することだけである。
