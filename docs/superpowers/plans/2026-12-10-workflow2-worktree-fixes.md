# workflow-2 の worktree の扱いの修正 実装計画 (Issue #17)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `docs/rules/workflow-2-implementation-stage.md` の手順 2 の差し戻しを「実装用 worktree を削除してから doc 修正専用の worktree を作り、手順 1 からやり直す」形に改め、差し戻しと手順 9 の worktree の削除条件を直す。

**Architecture:** 規約文書 1 ファイルだけの変更。手順 2 と手順 9 の箇条を書き換える。

**Tech Stack:** Markdown、Git Bash (検証コマンド)

**Spec:** [f009 feature doc](../specs/2026-12-10-f009-workflow2-worktree-fixes.md)、[design doc](../specs/2026-12-10-workflow2-worktree-fixes-design.md)。定める内容は f009 の `## 変更内容` を正とする。

## Global Constraints

- 変更するのは `docs/rules/workflow-2-implementation-stage.md` だけ
- 既存の見出しの名前を変えない。`## Issue ごとの手順(順序厳守・スキップ禁止)` の中で、行頭が `数字. ` の行を手順の番号付き行以外に足さない (検証コマンドが手順の範囲をこの行で切るため)
- 下の「規約に含める字句」を、指定した範囲にそのまま含める
- 文体は既存の規約に合わせる (「〜する」調、文中の安易な強調なし)

### 規約に含める字句

範囲の「手順 2」は `2. 計画:` で始まる行から `3. 実装:` で始まる行の直前まで、「手順 9」は `9. クリーンアップ:` で始まる行から `10. ` で始まる行の直前までを指す。

| ID | 範囲 | 字句 |
| --- | --- | --- |
| P1 | 手順 2 | `実装用の worktree を削除してから、doc 修正専用の worktree を作る` |
| P2 | 手順 2 | `手順 1 からやり直す` |
| P3 | 手順 2 | `docs/superpowers/plans/` 配下のファイルだけ |
| P4 | 手順 2 | `git log --name-only --format= origin/main..HEAD` |
| P5 | 手順 2 | `discard_changes: true` |
| P6 | 手順 2 | `git branch -D` |
| P7 | 手順 9 | `git -c core.quotePath=false diff --name-only --no-renames origin/main...HEAD` |
| P8 | 手順 9 | `git diff --name-only HEAD origin/main -- ` |
| P9 | 手順 9 | `ブランチで変更していないファイル` |

ファイル全体に含めない字句: `worktree は残す`、`git rebase origin/main`、`git diff --stat HEAD origin/main`。

## Review Focus

- 差し戻しの順序が「`approved` を外す → 実装用 worktree を削除 → ローカルブランチを削除 → doc 修正専用の worktree を作る」以外に読める書き方になる → T2 とタスクレビュー
- 「実装計画のコミットだけ」を役割で読める書き方が残り、`docs/thoughts/` を含むコミットで確認なしの削除ができてしまう → T5
- 手順 9 で比べるファイルの一覧が空のときに、パス指定なしの `git diff` になり全ファイルを比べてしまう → 一覧が空ならユーザーに確認すると書く (下の回答 3)
- 手順 9 の未変更の 2 条件 (`MERGED`、`git status --porcelain`) を書き換えの際に消す → T9
- 未付与経路の表の「実装指示待ち」を差し戻しに適用しない定めを消す → T3

## 実装計画で決めること への回答

f009 と Issue #17 の `## 実装計画で決めること` の 4 項目への回答。(A)〜(D) に関わる項目はなかった。

1. 文面と配置: 手順 2 の差し戻しの箇条 (`答える途中で (A)〜(D) に関わると分かった項目があれば` で始まる箇条) を書き換え、削除の条件はその箇条の下の字下げした箇条に書く。手順 9 は `ExitWorktree の \`action: "remove"\`` で始まる箇条の 2 つめの条件を書き換え、比べ方の補足を同じ箇条に続ける。手順 1 には注記を足さない (手順 2 が「手順 1 からやり直す」と書けば足りる)。`## 対象 Issue の決定` の未付与経路の共通事項にも書き添えない (作成順は差し戻しの箇条だけが持つ定めで、未付与経路の単独の起動では実装用 worktree がない)
2. 「実装計画のコミットだけ」の確かめ方: worktree 内で `git log --name-only --format= origin/main..HEAD` を実行し、出力の空でない各行が `docs/superpowers/plans/` で始まれば満たす。`origin/main..HEAD` は分岐点から HEAD までのコミットで、各コミットが変えたファイルが並ぶため、コミット単位の判定と同じになる。手順 2 の時点ではプッシュも squash マージもしていないので、分岐点は origin/main との merge-base に一致する。ブランチのコミットが 0 件なら出力は空で、条件を満たす
3. 手順 9 の比べ方: `git fetch origin main` のあと、`git -c core.quotePath=false diff --name-only --no-renames origin/main...HEAD` (3 点は merge-base から HEAD までの差分。`core.quotePath=false` は ASCII 以外の文字を含むパスをエスケープせずに出すため、`--no-renames` はリネーム元のパスも一覧に含めるため) でブランチで変更したファイルの一覧を得る。一覧のファイルをパスに並べて `git diff --name-only HEAD origin/main -- <ファイル> ...` を実行し、出力が空なら満たす。一覧が空のときはパスを指定しない `git diff` になり全ファイルを比べるため、比べずにユーザーに確認する
4. 検証の手段と期待値: 下の Task 1 の Step 1 の V1〜V10 (Git Bash、worktree のルートで実行)

---

### Task 1: workflow-2 の手順 2 と手順 9 の書き換え

**Files:**
- Modify: `docs/rules/workflow-2-implementation-stage.md` (手順 2 の差し戻しの箇条、手順 9 の `ExitWorktree` の削除条件の箇条)

**Interfaces:**
- Consumes: なし
- Produces: なし

- [ ] **Step 1: 検証コマンドを用意し、変更前に実行して RED を確かめる**

worktree のルートで、Git Bash で次のスクリプトを実行する。`S2` と `S9` は手順 2 と手順 9 の範囲を出力する。`has` は範囲の中に字句がある数を数える。

```bash
F=docs/rules/workflow-2-implementation-stage.md
S2() { awk '/^2\. 計画:/{f=1} /^3\. 実装:/{f=0} f' "$F"; }
S9() { awk '/^9\. クリーンアップ:/{f=1} /^10\. /{f=0} f' "$F"; }
has() { r=$1; shift; n=0; for s in "$@"; do $r | grep -qF -- "$s" && n=$((n+1)); done; echo "$n"; }
echo "V1 $(grep -c -e 'worktree は残す' -e 'git rebase origin/main' "$F")"
echo "V2 $(has S2 '実装用の worktree を削除してから、doc 修正専用の worktree を作る')"
echo "V3 $(has S2 '手順 1 からやり直す' '実装指示を待たずに' '「実装指示待ち」は、差し戻した経路には適用しない')"
echo "V4 $(has S2 'discard_changes: true' 'ユーザーに確認する')"
echo "V5 $(has S2 '`docs/superpowers/plans/` 配下のファイルだけ' 'git log --name-only --format= origin/main..HEAD' '同じコミット')"
echo "V6 $(has S2 'git branch -D')"
echo "V7a $(grep -cF 'git diff --stat HEAD origin/main' "$F")"
echo "V7b $(has S9 'git -c core.quotePath=false diff --name-only --no-renames origin/main...HEAD' 'git diff --name-only HEAD origin/main -- ')"
echo "V8 $(has S9 'ブランチで変更していないファイル')"
echo "V9 $(has S9 'PR が `MERGED`' 'git status --porcelain')"
```

期待値 (検証項目):

| ID | 検証項目 | 期待値 |
| --- | --- | --- |
| V1 | T1 | `V1 0` |
| V2 | T1・T2 | `V2 1` |
| V3 | T3 | `V3 3` |
| V4 | T4 | `V4 2` |
| V5 | T5 | `V5 3` |
| V6 | T6 | `V6 1` |
| V7 | T7 | `V7a 0` と `V7b 2` |
| V8 | T8 | `V8 1` |
| V9 | T9 | `V9 2` |

V10 (T10) はコミットの後に `git diff --name-only origin/main...HEAD` を実行し、`docs/superpowers/plans/` と `docs/thoughts/` で始まる行を除いた出力が `docs/rules/workflow-2-implementation-stage.md` の 1 行だけであることを確かめる。

変更前は V1 が `1` 以上、V2・V5・V7a・V7b・V8 が期待値と異なることを確かめる。

- [ ] **Step 2: 手順 2 の差し戻しの箇条を書き換える**

f009 の `### 手順 2 の差し戻し` と `### 差し戻しで worktree を削除する条件` の内容を、P1〜P6 を含めて書く。順序は「`approved` を外す → 実装用の worktree を ExitWorktree で削除して main のチェックアウトに戻る → 改名したローカルブランチを `git branch -D` で消す → 未付与経路の feature doc を修正する経路で修正する」とし、リモートのブランチは削除しない (手順 7 までプッシュしない) ことを書く。削除の条件は上の回答 2 のとおり書く。現行の箇条にある、合意要件の再確認 (workflow-1 の `## エスカレーション`) と、「実装指示待ち」を差し戻した経路に適用しない定めは残す。

- [ ] **Step 3: 手順 9 の削除条件を書き換える**

`git diff --stat HEAD origin/main` の条件を、上の回答 3 の比べ方 (P7・P8) に置き換える。ブランチで変更していないファイル (P9) の違いは条件を妨げないこと、差分が残る場合と一覧が空の場合はユーザーに確認することを書く。「PR が `MERGED`」と「`git status --porcelain` が空」の 2 条件と、`discard_changes: true` の注意書きは変えない。

- [ ] **Step 4: V1〜V9 を実行し、すべて期待値になることを確かめる**

- [ ] **Step 5: コミットし、V10 を実行する**

```bash
git add docs/rules/workflow-2-implementation-stage.md
git commit -m "docs: workflow-2 の差し戻しと手順 9 の worktree の扱いを直す (#17)"
```

帰属行は実行するエージェント自身のセッションの指定に従って付ける。
