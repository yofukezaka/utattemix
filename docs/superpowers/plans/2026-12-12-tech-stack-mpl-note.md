# f050 tech-stack のライセンス表に MPL-2.0 の許可を書く Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `docs/tech-stack.md` のライセンス表の「個別に判断」の行の「扱い」に、MPL-2.0 が ADR 0003 で許可済みであることを加える。

**Architecture:** 文書 1 行だけの変更で、コードとアプリの挙動は変えない。 変更後の行は本計画が literal で定める。 検証は `git grep` と `git diff --numstat` の出力を、本計画の literal の期待値と比べて行う。

**Tech Stack:** Markdown、git。

**Spec:** [docs/superpowers/specs/2026-12-12-f050-tech-stack-mpl-note.md](../specs/2026-12-12-f050-tech-stack-mpl-note.md) (feature doc)、[docs/superpowers/specs/2026-12-12-tech-stack-mpl-note-design.md](../specs/2026-12-12-tech-stack-mpl-note-design.md) (design doc)。 Issue: #97。

## Global Constraints

- 変えるのは `docs/tech-stack.md` の `| 個別に判断 |` で始まる 1 行の「扱い」の列だけである。 「区分」と「例」の列は変えない
- `deny.toml`、ADR (`docs/adr/`。 `docs/adr/README.md` を含む)、`crates/` のコード、ほかの文書は変えない
- LGPL は「例」の列に残し、「扱い」の列で許可済みとは書かない
- 置き換える行のほかは、空白と改行を含めて 1 文字も変えない。 行末の空白を足さない。 ファイルの改行コードを変えない
- コミットメッセージは `docs: <日本語の要約>` の形にする

## 実装計画で決めたこと

feature doc の `## 実装計画で決めること` は 1 項目である。

| 項目 | 決めたこと |
| --- | --- |
| V1〜V4 を確かめる手段 | V1〜V3 は Step 1 と Step 3 の `git grep` で確かめる (変更後の行の全体を固定文字列で探す)。 V4 は `git diff --numstat` と `git diff --name-status` で確かめる。 「区分」と「例」の列が変更前と同じであることは、変更後の行の全体の一致で確かめる (行の全体に 2 つの列が含まれる) |

## Review Focus

- 置き換えた行の列の数が、同じ表のほかの行と同じ 3 列であること
- 足したリンクの先 `docs/adr/0003-decoder-symphonia.md` が実在し、MPL-2.0 を許可に加えると書いていること
- 置き換えた行のほかに、行末の空白や改行コードの差分が出ていないこと (`git diff --numstat` が `1 1`)
- 「扱い」の列が LGPL を許可済みとして挙げていないこと

---

### Task 1: 「個別に判断」の行の「扱い」に MPL-2.0 の許可を加える

**Files:**
- Modify: `docs/tech-stack.md` (`## ライセンス` の表の `| 個別に判断 |` で始まる 1 行)

文書だけのタスクで、`cargo test` の対象になるコードはない。 テストに当たるのは Step 1 と Step 3 の検証コマンドである。 Step 1 で変更前の出力 (RED) を確かめてから編集し、Step 3 で変更後の出力 (GREEN) を確かめる。 コマンドは 1 つずつ実行し、`&&` や `|` でつながない。

- [ ] **Step 1: 変更前の検証コマンドの出力を確かめる (RED)**

次のコマンドを実行し、出力が期待値のとおりであることを確かめる。 期待値と違う場合は、編集に進まず報告する。

```bash
git grep -c 'MPL-2.0 は \[ADR 0003\](adr/0003-decoder-symphonia.md)' -- docs/tech-stack.md
```

期待値: 出力なし (exit 1)。

```bash
git grep -c '^| 個別に判断 | MPL-2.0、LGPL、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause | ' -- docs/tech-stack.md
```

期待値: `docs/tech-stack.md:1`。

- [ ] **Step 2: 行を置き換える**

`docs/tech-stack.md` の `| 個別に判断 |` で始まる行の全体を、次の行に置き換える。

```text
| 個別に判断 | MPL-2.0、LGPL、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause | 採用前に ADR で、配布形態と義務を整理してから決める。MPL-2.0、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause は ADR で許可した（MPL-2.0 は [ADR 0003](adr/0003-decoder-symphonia.md)、OFL-1.1 と Ubuntu-font-1.0 は [ADR 0001](adr/0001-gui-eframe-egui.md)、BSD-1-Clause は [ADR 0010](adr/0010-engine-realtime.md)） |
```

- [ ] **Step 3: 変更後の検証コマンドの出力を確かめる (GREEN)**

V1〜V3 (変更後の行の全体を固定文字列で探す。 「区分」「例」「扱い」の 3 つの列を含む):

```bash
git grep -cF '| 個別に判断 | MPL-2.0、LGPL、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause | 採用前に ADR で、配布形態と義務を整理してから決める。MPL-2.0、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause は ADR で許可した（MPL-2.0 は [ADR 0003](adr/0003-decoder-symphonia.md)、OFL-1.1 と Ubuntu-font-1.0 は [ADR 0001](adr/0001-gui-eframe-egui.md)、BSD-1-Clause は [ADR 0010](adr/0010-engine-realtime.md)） |' -- docs/tech-stack.md
```

期待値: `docs/tech-stack.md:1`。

V3 (「扱い」の列が LGPL を許可済みとして挙げていない。 LGPL はこの文書に 1 回だけ、「例」の列に出る):

```bash
git grep -c 'LGPL' -- docs/tech-stack.md
```

期待値: `docs/tech-stack.md:1`。

V4:

```bash
git diff --numstat
```

期待値: `1	1	docs/tech-stack.md` の 1 行だけ。

- [ ] **Step 4: コミットする**

```bash
git add docs/tech-stack.md
git commit -m "docs: tech-stack のライセンス表に MPL-2.0 の許可を書く (#97)"
```

コミットの後に `git status --porcelain` の出力が空であることを確かめる。 プッシュはしない。

### Task 2: 完了検証 (オーケストレーター)

ファイルは変えない。 Task 1 のコミットの後に、オーケストレーターが次を実行する。

- [ ] Step 3 の `git grep` を、コミット済みの内容に対して実行し直す
- [ ] V4: `git diff --name-status origin/main...HEAD` の出力が、`A	docs/superpowers/plans/2026-12-12-tech-stack-mpl-note.md` と `M	docs/tech-stack.md` の 2 行 (と、判断記録を書いた場合は `A	docs/thoughts/` で始まる行) だけである。 `git diff --numstat origin/main...HEAD -- docs/tech-stack.md` の出力が `1	1	docs/tech-stack.md` である
- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` がすべて通る
