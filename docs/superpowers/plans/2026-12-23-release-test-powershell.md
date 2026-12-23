# PowerShell から動かしても下書きのテストが通るようにする Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 公開のワークフローのテストを、PowerShell と Git Bash のどちらから動かしても同じ結果にする (#327)。

**Architecture:** テストが作る `launch.sh` で、`cygpath` を呼ぶ前に `/usr/bin` を PATH に足す。 段を流すときの順は今と同じにする。

**Tech Stack:** PowerShell、Git Bash

**Spec:** [f172](../specs/2026-12-23-f172-release-test-powershell.md)、[design doc](../specs/2026-12-23-recent-list-and-release-test-design.md)

## Global Constraints

- 段を流すときに見つかる順は「偽の `gh` と `sleep` の置き場所 → `/usr/bin` → 元の PATH」
- 偽の `gh` と `sleep` が先頭にないときに、段を流さず終了コード 97 で終え、その件を `NG` にする扱いを変えない
- 確かめる件 (Y1〜Y9、S1〜S7、D1〜D11) の数と中身、`release.yml`、`ci.yml` を変えない
- スクリプトの冒頭の「git と Git Bash が要る」は残す
- `docs/thoughts/2026-12-23-release-docs-choices.md` は変えない

## Review Focus

- 本物の `gh` と `sleep` を使う道が増えていないか
- 偽の `gh` の中の `cygpath` も、PATH にない環境で見つかるか

## 実装計画で決めること

| 項目 | 決定 |
| --- | --- |
| PATH の行 | `fake=$(cygpath -u "$FAKE_BIN")` の前に `export PATH="/usr/bin:$PATH"` を足す。 次の `export PATH="$fake:/usr/bin:$PATH"` は変えない (`/usr/bin` が 2 回並ぶが、見つかる順は同じ) |
| コメント | `PowerShell から起動すると、/usr/bin が PATH になく cygpath が見つからないことがある` |
| W1 の環境 | 子の `pwsh -NoProfile` の PATH から、`cygpath.exe` のあるフォルダをすべて除く。 `Get-Command cygpath` で見つからないことと、`git` が見つかることを確かめてから流す |
| W3 の書き換え | リポジトリの外の一時フォルダではなく、`scripts/` の元のファイルを一時的に書き換えて流し、`git checkout` で戻す (スクリプトが自分の場所からワークフローを探すため)。 2 つ目の `export PATH` から `$fake:` を除く。 97 で終わることと、段の出力がないことで、本物の `gh` が呼ばれていないことを確かめる |

---

### Task 1: PATH をそろえ、断りを消す

**Files:**
- Modify: `scripts/test-release-workflow.ps1` (`launch.sh` の中身)、`docs/release.md` (`### 配布のスクリプトやワークフローを変えたとき`)

- [ ] **Step 1: 今の失敗を確かめる (W1 の環境)**

Expected: D1〜D11 が `NG`、終了コード 1

- [ ] **Step 2: `launch.sh` を直し、W1〜W3 を確かめる**

Run: W1 の環境と Git Bash のそれぞれで `pwsh scripts/test-release-workflow.ps1`
Expected: どちらも全件 `ok`、終了コード 0。 W3 の書き換えでは D1〜D11 だけが `NG`、終了コード 1。 戻した後の `git status` に書き換えが残らない

- [ ] **Step 3: `docs/release.md` から、Git Bash で実行するという文 (かっこの中を含む) を消す**

- [ ] **Step 4: コミットする**

`fix: PowerShell から動かしても公開のワークフローのテストが通るようにする (#327)`
