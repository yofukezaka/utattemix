# Phase を進めるときに README を同じ PR で更新する規約 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development で実行する。 手順はチェックボックス (`- [ ]`) で追う。

**Goal:** `CLAUDE.md` の `## リリース段階` に、現在の Phase を進めるときは README の開発状況とロードマップも同じ PR で更新する、という 1 文を加える。

**Architecture:** 文書だけの変更。 コードは変えない。

**Tech Stack:** Markdown、PowerShell 7

- Issue: #95
- feature doc: `docs/superpowers/specs/2026-12-12-f044-readme-update-rule.md`
- design doc: `docs/superpowers/specs/2026-12-12-doc-audit-fixes-design.md` (合意要件 9)

## 実装計画で決めること への答え

### 1 文の文面と位置

`## リリース段階` の既存の箇条 (表の下の 3 つ: 「Phase 3 の完了を初期リリースとする。」「Phase 3 の完了 (初期リリース) で、…」「各段階の終わりで、…」) の **最後の箇条の後** に、次の 1 つの箇条を加える。 合意要件 9 の文を主文としてそのまま使い、対象と更新する 2 か所を同じ箇条の続きの文で示す (既存の箇条と同じく、文の間は全角句点の後に半角スペース 1 つ)。

```markdown
- 現在の Phase を進めるときは README の開発状況とロードマップも同じ PR で更新する。 対象は、この節の「現在の Phase：」の値を変える PR で、その PR で `README.md` の `> **開発状況**` の行と `## ロードマップ` の表の「状況」の列を、変えた後の Phase に合わせる。
```

最後の箇条の後に置くのは、既存の 3 つの箇条が段階の定義と各段階の終わりの状態を述べ、加える箇条は Phase の値を変える PR の手順であるため、定義の後に続けるのが自然なためである。

### V1〜V3 を確かめる手段

検証コマンドで確かめ、完了報告に出力を貼る。

| ID | コマンド | 期待値 |
| --- | --- | --- |
| V1 | `Select-String -Path CLAUDE.md -Pattern 'README の開発状況とロードマップも同じ PR で更新する'` と、`Select-String -Path CLAUDE.md -Pattern '^## '` | 前者は 1 行で、その行番号が `## リリース段階` の見出しの行番号より大きく、その次の `## ` 見出し (`## 作業の進め方`) の行番号より小さい。 その行に `現在の Phase：`、`> **開発状況**`、`## ロードマップ`、`「状況」の列` の 4 つの文字列が含まれる (4 つそれぞれを `Select-String -Path CLAUDE.md -SimpleMatch -Pattern '<文字列>'` で照合し、どれも出力が前者と同じ 1 行だけ) |
| V2 | `Select-String -Path CLAUDE.md -Pattern 'README\.md|README の'` | 出力は 2 行。 既存の `docs/adr/README.md` の行 (`## 開発コマンドと規約`) と V1 の 1 行だけで、ほかの節に README の更新を定める文がない |
| V2 / V3 | `git diff origin/main...HEAD -- CLAUDE.md` | 差分の `+` で始まる本文の行は V1 の 1 行だけで、`-` で始まる本文の行はない (「現在の Phase：2」、段階の表、既存の箇条は変わらない) |
| V3 | `git fetch origin main` のあと `git diff --name-only origin/main...HEAD` | `CLAUDE.md` と `docs/superpowers/plans/2026-12-12-readme-update-rule.md` の 2 行だけ |

## Task 1: CLAUDE.md の `## リリース段階` に 1 文を加える

**Files:**
- Modify: `CLAUDE.md`

Rust のコードがないため、TDD の RED は「変更前に V1 のコマンドが出力なしであること」の確認で代える。

- [ ] **Step 1 (RED):** `Select-String -Path CLAUDE.md -Pattern 'README の開発状況とロードマップも同じ PR で更新する'` が出力なしであることを確かめる
- [ ] **Step 2:** `CLAUDE.md` の `## リリース段階` の最後の箇条 (「- 各段階の終わりで、起動して使える状態を保つ。現在の Phase より先の機能には手を付けない。」) の直後の行に、`### 1 文の文面と位置` の箇条を 1 行加える。 ほかは変えない
- [ ] **Step 3 (GREEN):** V1・V2 のコマンドを実行し、期待値と照らす
- [ ] **Step 4:** コミットする

```powershell
git add CLAUDE.md
git commit -m "docs: Phase を進めるときに README を同じ PR で更新する規約を CLAUDE.md に加える"
```

- [ ] **Step 5:** V2 / V3 の `git diff` のコマンドと V3 のコマンドを実行し、期待値と照らす

## 完了検証 (オーケストレーター)

`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` の 4 つ。 加えて V1〜V3 をオーケストレーターが再実行する。
