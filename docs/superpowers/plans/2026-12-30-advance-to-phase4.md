# Phase を 4 に進める 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `CLAUDE.md` と `README.md` の現在の段階を Phase 4 に進める (Issue #509)。

**Architecture:** 文書だけを変える。 コードもアプリの中の文も変えない。

**Tech Stack:** Markdown

**Spec:** `docs/superpowers/specs/2026-12-30-f245-advance-to-phase4.md`、`docs/superpowers/specs/2026-12-30-phase4-review-fixes-design.md` (A-1)

## Global Constraints

- 変えるファイルは `CLAUDE.md` と `README.md` だけとする (この実装計画を除く)
- `README.md` の `## 特徴` と、`CLAUDE.md` の段階の表は変えない
- 使える機能の説明の中身と、ロードマップの Phase 3・Phase 4 以外の行は変えない
- 版の番号と `CHANGELOG.md` は変えない

## 「実装計画で決めること」への答え

- 開発状況の行の言い回し: 冒頭の 1 文「Phase 3（タイミング編集）の開発中です。」だけを、下の Task 1 の文に置き換える。 残りの文は 1 字も変えない。 末尾の「初期リリース（Phase 3 の完了時点）で使える機能を基準に書いています」は、Phase 4 の開発中も正しいので残す

## Review Focus

- なし。 文書だけの変更で、入力も動作もない。 誤読 (Phase 4 の機能がもう使えると読める) は、冒頭の文に「まだ使えません」と書いて防ぐ

### Task 1: CLAUDE.md と README.md を Phase 4 に合わせる

**Files:**
- Modify: `CLAUDE.md` (`## リリース段階`)
- Modify: `README.md` (`> **開発状況**` の行、`## ロードマップ` の表)

文書だけの変更で自動テストの対象がないため、変更の前後の `grep` で確かめる。

- [ ] **Step 1: 変更前に確認のコマンドが当たらないことを見る**

Run: `grep -c "現在の Phase：4" CLAUDE.md`
Expected: `0`

- [ ] **Step 2: 次の 4 か所を置き換える**

| ファイル | 変更前 | 変更後 |
| --- | --- | --- |
| `CLAUDE.md` | `現在の Phase：3` | `現在の Phase：4` |
| `README.md` の開発状況の冒頭 | `Phase 3（タイミング編集）の開発中です。` | `Phase 3（タイミング編集）までが完了し、Phase 4（オリジナルとの比較）の開発中です。Phase 3 までの機能が使えます。Phase 4 の機能はまだ使えません。` |
| `README.md` のロードマップの Phase 3 の行の「状況」 | `開発中` | `完了` |
| `README.md` のロードマップの Phase 4 の行の「状況」 | `予定` | `開発中` |

- [ ] **Step 3: 差分を確かめる**

Run: `git diff --word-diff --stat` と `git diff --word-diff`
Expected: 変わったファイルは `CLAUDE.md` と `README.md` の 2 つ。 差分は Step 2 の 4 か所だけ

- [ ] **Step 4: コミットする**

`git add CLAUDE.md README.md` の後、`docs: Phase を 4 に進める (#509)` でコミットする
