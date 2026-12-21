# コミットの種別・原則 3・NEEDS_CONTEXT の整理 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** Issue #226 の 3 点の定めの整理を行う。

**Architecture:** 3 ファイルの 4 箇所を書き換える。 文言は本計画で確定し、そのまま使う。

**Tech Stack:** Markdown

**Spec:** `docs/superpowers/specs/2026-12-22-f106-small-rule-fixes.md`

## Global Constraints

- 変えるのは下の 4 箇所だけ。 spec の `### 変えないもの` に触れない
- 行の改行コードと文字コードは元のファイルのまま

## Review Focus

- 文書の変更のみのため、テストで押さえる入力はない。 レビューでは、置き換えた文が周囲の文と矛盾しないことと、原則 3 が workflow-1 の `## 登録 Issue` 節への追記を禁じると読めないことを確かめる

---

### Task 1: 3 点の整理

**Files:**
- Modify: `CLAUDE.md` (コミットの種別の箇条、原則 3)
- Modify: `docs/rules/consultant-usage.md` (`## code-reviewer の判定不能`)
- Modify: `.claude/agents/code-reviewer.md` (`## 守ること`)

- [ ] **Step 1: コミットの種別の箇条を次の 1 行に置き換える**

```
- コミットメッセージは `<種別>: <要約>` の形で、要約を日本語で書く。 種別は `feat`、`fix`、`style`、`refactor`、`docs`、`perf`、`test`、`build`、`ci`、`chore` から選ぶ。
```

- [ ] **Step 2: 原則 3 を次の 1 行に置き換える**

```
3. オーケストレーターは仕様書とコードを直接書かない。 design doc / feature doc の執筆とレビュー、コードの実装とレビューはサブエージェントに委譲する。 例外として、オーケストレーターが直接行ってよい機械的な修正は、design doc / feature doc の意味・挙動を変えないもの (誤字・脱字の修正、リンク切れの修正、Markdown の書式の修正) に限る。 例外を使える経路などの条件は [workflow-1-design-stage.md](docs/rules/workflow-1-design-stage.md) の `## spec-writer への委譲` に従う
```

- [ ] **Step 3: 2 ファイルの「補った後もなお情報が足りない場合の扱いは、ここでは定めない。」の 1 文だけを、次の同じ文に置き換える**

```
補った後もなお情報が足りず判定そのものを返せない場合は、相談の前後を問わず `NEEDS_CONTEXT` を返す。
```

- [ ] **Step 4: 検証**

| 項目 | コマンドと期待値 |
| --- | --- |
| V1 | `grep -c '`feat`、`fix`、`style`、`refactor`、`docs`、`perf`、`test`、`build`、`ci`、`chore`' CLAUDE.md` が 1。 10 種の順は `.claude/skills/create-github-issue/SKILL.md` の `### タイプ一覧` の表と目視で一致 |
| V2・V3・V4 | 目視。 `ls docs/rules/workflow-1-design-stage.md` が成功し、`grep -c '^## spec-writer への委譲' docs/rules/workflow-1-design-stage.md` が 1 |
| V5 | `grep -rc 'ここでは定めない' docs/rules/consultant-usage.md .claude/agents/code-reviewer.md` が両方 0。 `grep -c '補った後もなお情報が足りず判定そのものを返せない場合は' ` が各ファイル 1 |
| V6 | `git diff --stat origin/main -- . ':!docs/superpowers/plans' ':!docs/thoughts'` が 3 ファイル、`4 insertions(+), 4 deletions(-)` |

- [ ] **Step 5: Commit** (`docs: コミットの種別・原則 3・NEEDS_CONTEXT の定めを整理する`)
