# f065: feature-id の採番の規則 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 設計ステージの規約 (workflow-1) と `spec-writer` のエージェント定義に、feature-id の採番の規則・3 回の確認・振り直しの手順を加える。

**Architecture:** 加える文は Issue #121 の本文と feature doc で文面まで決まっている。 実装は、その文面を指定の箇所にそのまま置くこと。

**Spec:** [docs/superpowers/specs/2026-12-12-f065-feature-id-numbering-rule.md](../specs/2026-12-12-f065-feature-id-numbering-rule.md) (Issue #121)

## Global Constraints

- 文面は Issue #121 の本文 (`gh issue view 121`) の W1〜W4 と S1〜S4 のコードブロックの中身を、1 文字も変えずに使う (feature doc の同じ節と同じ文面)
- 2 ファイルで変えるのは W1〜W4 と S1〜S4 の箇所だけ。 ほかの文、空行の数、見出しは変えない
- 変えてよいファイルは `docs/rules/workflow-1-design-stage.md` と `.claude/agents/spec-writer.md` だけ (この計画は別)
- W3 の節の中の相対リンク (`../../CLAUDE.md`、`../thoughts/2026-12-12-duplicate-feature-ids-f026-f029.md`) と S2・S4 のリンク (`../../docs/rules/workflow-1-design-stage.md`) は、置いたファイルから解決する
- コミットメッセージは `<種別>: <日本語の要約>`

## 実装計画で決めること への回答

V1〜V10 はすべてコマンドで確かめる (Task 1 の確認の手順)。 文面の一致は、Issue の本文のコードブロックを取り出したファイルと、変えた後のファイルを Python で突き合わせて確かめる (それぞれのブロックが部分文字列として含まれる。 W1 は置き換え後の箇条の末尾として含まれる)。 位置は見出しの行番号の順序で、範囲は `git diff --stat` と `git diff` の hunk で確かめる。

---

### Task 1: workflow-1 と spec-writer.md に文面を加える

**Files:**
- Modify: `docs/rules/workflow-1-design-stage.md` (W1〜W4)
- Modify: `.claude/agents/spec-writer.md` (S1〜S4)

**作るもの:** Issue #121 の本文の `### workflow-1 の変更` と `### spec-writer.md の変更` に書かれた 8 か所の変更を、書かれた位置に、書かれた文面で加える。

**確認 (すべて実行し、結果を報告に書く):**
- [ ] V1・V2・V3〜V7・V9 (workflow-1): Issue の本文から W2〜W4 と W1 の置き換え後の末尾のコードブロックを取り出し、どれも `docs/rules/workflow-1-design-stage.md` に部分文字列として含まれる。 W2 の置き換え前の箇条は含まれない。 `### feature-id の採番` の行が `## spec-writer への委譲` より後で `## レビューゲート` より前にある
- [ ] V8 (spec-writer.md): S1〜S4 のコードブロックがどれも含まれる。 S1 の置き換え前の箇条は含まれない。 S4 の段落が `## 入力` の中、S2 が `## 守ること` の中、S3 が `## 完了報告` の中にある
- [ ] V9 リンク: W3 と S2・S4 の相対リンクの先のファイルが存在する
- [ ] V10: `git diff --stat origin/main` のファイルが workflow-1、spec-writer.md、この計画だけ。 `git diff origin/main -- docs/rules/workflow-1-design-stage.md .claude/agents/spec-writer.md` の削除行が W2 と S1 の置き換え前の箇条と、W1 で「。 」を足す前の手順 3 の箇条の行、W4 で文を続ける前の段落の行だけ
- [ ] コミット `docs: feature-id の採番の規則を設計ステージの規約に加える (#121)`
