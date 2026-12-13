# CI が付かない PR の条件を ci.yml の paths-ignore に合わせる 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `docs/rules/workflow-2-implementation-stage.md` の手順 8 の、 CI が付かない PR の説明と CI 確認の省略条件を、 `.github/workflows/ci.yml` の `paths-ignore` を正本とする形に改める。

**Architecture:** 規約文書の 1 段落 (101 行目の箇条) だけを書き換える。 パターンの一覧は規約に書き写さず、 ci.yml を参照させる。

**Tech Stack:** Markdown

**Spec:** GitHub Issue #130 (feature doc はない。 Issue の本文が仕様の正本)

## Global Constraints

- 変更するファイルは `docs/rules/workflow-2-implementation-stage.md` だけとする
- 手順 8 のほかの規定 (ci.yml 導入前の扱い、 PR の diff の最終検証とマージは通常どおり行うこと、 doc 修正専用の worktree にも適用されること) の意味を変えない
- パターンの一覧を規約の本文に書き写さない。 例として挙げる場合は「現在の ci.yml では」と時点を示す
- 文体は周囲の規約の文に合わせる (常体、文の区切りの後に半角空白)

## Review Focus

1. PR の変更の一部だけが paths-ignore に当たる場合 (例: `docs/` と `crates/` の両方を変える PR) は CI が走るので、省略の条件は「変更がすべていずれかのパターンに当たる」でなければならない
2. `push` と `pull_request` で paths-ignore が異なる将来に備え、参照するのは `pull_request` の `paths-ignore` であること
3. 「no checks reported」以外の状態 (CI が失敗、保留のまま) を省略の対象にしていないこと
4. 書き換え後も `## 対象 Issue の決定` の doc 修正専用の worktree への準用の文が残っていること
5. 書き換えで ci.yml を変えた PR 自体 (ci.yml は paths-ignore に当たらない) に CI が付くことと矛盾しないこと

---

### Task 1: 手順 8 の CI 省略の条件を書き換える

**Files:**
- Modify: `docs/rules/workflow-2-implementation-stage.md` (手順 8 の 1 つ目の下位の箇条、 `- \`.github/workflows/ci.yml\` を導入するまでは、` で始まる行)

**Interfaces:**
- Consumes: なし
- Produces: なし

規約文書には自動テストがないため、 TDD の RED の代わりに、 Step 1 で書き換え前に受け入れ条件に反する箇所を grep で示し、 Step 3 で同じ grep が消えたことを確かめる。

- [ ] **Step 1: 書き換え前の状態を確かめる**

Run: `grep -n 'paths-ignore: docs/\*\*\|`docs/\*\*` のみに収まって' docs/rules/workflow-2-implementation-stage.md`
Expected: 101 行目が 1 件以上ヒットする

- [ ] **Step 2: 箇条の後半を書き換える**

「ci.yml を導入した後も、」から「CI 通過の確認だけを省略する。」までを、次の意味の文に置き換える。 それ以外の文は変えない。

- ci.yml を導入した後も、 PR の変更がすべて `.github/workflows/ci.yml` の `pull_request` の `paths-ignore` のいずれかのパターンに当たる場合は、ワークフローが起動せず CI が 1 つも付かず、 `gh pr checks` は「no checks reported」を返す
- パターンの正本は ci.yml であり、本規約には書き写さない (例として「現在の ci.yml では `docs/**` などを指定している」程度の時点つきの言及は可)
- 規定がないと CI の障害と区別できないため、 PR の変更ファイル (`gh pr diff <PR 番号> --name-only`) がすべて ci.yml の `paths-ignore` のいずれかのパターンに当たることを確認したうえで、 `gh pr checks --watch` による CI 通過の確認だけを省略する。 1 つでも当たらないファイルがあれば省略しない

- [ ] **Step 3: 書き換え後を確かめる**

Run: `grep -n 'paths-ignore: docs/\*\*\|`docs/\*\*` のみに収まって' docs/rules/workflow-2-implementation-stage.md` → Expected: ヒットなし (exit 1)
Run: `git diff --stat` → Expected: `docs/rules/workflow-2-implementation-stage.md` の 1 ファイルだけ
Run: `git diff` → Expected: 変わった行は手順 8 の 1 つ目の下位の箇条だけ

- [ ] **Step 4: Commit**

```bash
git add docs/rules/workflow-2-implementation-stage.md
git commit -m "docs: CI が付かない PR の条件を ci.yml の paths-ignore に合わせる"
```
