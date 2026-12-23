# クレートの構成図の訂正 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `docs/tech-spec.md` の `## 全体構成` の図を、実際のクレートの依存に合わせる (#317)。

**Architecture:** 文書だけの変更である。 図のコードブロックを feature doc の内容に置き換え、読み方を 1 行添える。

**Tech Stack:** Markdown

**Spec:** [docs/superpowers/specs/2026-12-23-f166-crate-diagram.md](../specs/2026-12-23-f166-crate-diagram.md)

## Global Constraints

- 変更するのは `docs/tech-spec.md` の `## 全体構成` だけとする。 `## クレート構成`、コード、`Cargo.toml` は変えない
- vox-core の vox-dsp、vox-app の vox-render、vox-testkit は図に描かない

## Review Focus

なし。 文書だけの変更で、入力も失敗の経路もない。

## 実装計画で決めること

feature doc と Issue のどちらも「なし」である。

---

### Task 1: 全体構成の図を直す

**Files:**
- Modify: `docs/tech-spec.md` (`## 全体構成`)

**Interfaces:** なし

自動テストは書かない (文書だけの変更で、合意要件 1 は「テスト対象外」)。 下の照合で代える。

- [ ] **Step 1: 図のコードブロックの中身を次に置き換える**

```text
vox-app（GUI）
  └─ vox-core（編集セッション・Undo/Redo・ジョブ管理・GUI向けAPI） ── vox-separator（未作成。別プロセス）
       ├─ vox-analysis → vox-dsp、vox-model
       ├─ vox-render   → vox-dsp、vox-model
       ├─ vox-engine   → vox-dsp、vox-model
       ├─ vox-io       → vox-model
       └─ vox-model
```

- [ ] **Step 2: 図のコードブロックの直後に、空行を挟んで次の 1 行を加える**

```markdown
「→」の右は、そのクレートが `[dependencies]` に持つワークスペースのクレートである。枝の下も、上のクレートが `[dependencies]` に持つクレートである（未作成の vox-separator を除く）。
```

- [ ] **Step 3: 図を `Cargo.toml` と照合する (D1〜D3)**

Run: `awk 'FNR==1{s=""} /^\[/{s=$0} s=="[dependencies]" && /^vox-/{print FILENAME": "$1}' crates/*/Cargo.toml`
Expected: 次の 13 行だけが出て、図と過不足がない。

```text
crates/vox-analysis/Cargo.toml: vox-dsp
crates/vox-analysis/Cargo.toml: vox-model
crates/vox-app/Cargo.toml: vox-core
crates/vox-core/Cargo.toml: vox-analysis
crates/vox-core/Cargo.toml: vox-engine
crates/vox-core/Cargo.toml: vox-io
crates/vox-core/Cargo.toml: vox-model
crates/vox-core/Cargo.toml: vox-render
crates/vox-engine/Cargo.toml: vox-dsp
crates/vox-engine/Cargo.toml: vox-model
crates/vox-io/Cargo.toml: vox-model
crates/vox-render/Cargo.toml: vox-dsp
crates/vox-render/Cargo.toml: vox-model
```

Run: `git diff --stat`
Expected: `docs/tech-spec.md` だけが変わっている。

- [ ] **Step 4: コミットする**

`git add docs/tech-spec.md` のあと、`docs: 全体構成の図を実際のクレートの依存に合わせる (#317)` でコミットする。
