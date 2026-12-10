# Phase 2 準備の実装で、セッションの worktree を使い回す

- 日付: 2026-12-11
- 対象: Issue #23〜#29 (f012〜f018) の実装ステージの手順 1 と手順 9

## 状況

実装を始めたセッションが、すでにアプリが作った worktree の中にあった。 workflow-2 の手順 1 は EnterWorktree で worktree を作ると定めるが、worktree のセッションの中からは EnterWorktree の `name` で新しい worktree を作れない (同 doc の手順 2 の差し戻しの項が同じ制約を書いている)。

## 選択肢

- (a) セッションの worktree をそのまま使う。 Issue ごとに、`origin/main` の先頭から `issue-<番号>-<slug>` のブランチを作り直す
- (b) ユーザーに、main のチェックアウトでセッションを開き直してもらう

## 決定

(a)。

## 理由

- 手順 1 の目的 (main に直接コミットしない、隔離した作業ツリーで作業する、ブランチ名を `issue-<番号>-<slug>` にする) は (a) でも満たせる
- (b) は、ユーザーの「依存関係順に順次実装」という指示を止めてしまう

## 扱い

- 手順 9 の worktree の削除は行わない。 PR が `MERGED` であることを確かめた後、`git fetch origin main`、`git switch -c issue-<次の番号>-<slug> origin/main` で次のブランチを作り、前のローカルブランチを `git branch -D` で消す
- それ以外の手順 (計画、TDD、検査、レビュー、PR、マージの確認、リモートのブランチの削除) は規約どおりに行う
