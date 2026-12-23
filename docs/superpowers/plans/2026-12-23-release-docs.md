# 入手方法と公開の手順の文書 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 使う人が README から ZIP を手に入れられ、公開する人が `docs/release.md` だけを見て、公開の準備から公開の後までを行える。

**Architecture:** 文書だけを変える。 README の文は feature doc の全文を使う。 手順書のコマンドは、実際のスクリプトとワークフローの記録で 1 つずつ動かして確かめる。

**Tech Stack:** Markdown。 `gh`、PowerShell 7。

**Spec:** `docs/superpowers/specs/2026-12-22-f157-*.md` (Issue #287)、`docs/superpowers/specs/2026-12-22-phase3-release-design.md` の `### 公開の流れ`

## Global Constraints

- 文と項目は feature doc を正とする。 README の 2 つの節は、書かれた文をそのまま使う
- README のロードマップと開発状況の行、`CLAUDE.md` の「現在の Phase」とほかの Phase の行、ADR 0001・0003・0010、`docs/spec.md` は変えない
- 手元のパス、アカウント名、パソコンの名前を書かない。 リポジトリは公開
- `docs/release.md` は、Rust や GitHub に詳しくない人が、上から順に行える書き方にする。 人が行うことと、実装者 (AI) が行うことを、項目ごとに示す
- コミットは `docs: <日本語の要約> (#287)`

## `## 実装計画で決めること` への答え

- **手順書の見出し**: feature doc の `### 公開の手順書` の 10 項目を、番号付きの `## ` の見出しにし、この順で置く。 コマンドは、行う場所 (リポジトリのルート) と、成功したときに見えるものを添えたコードブロックにする。 版は `0.1.0` を例にし、置き換える所を示す
- **実機の確認の結果の表**: 公開の準備の Issue に貼る形を、手順書に置く。 上に「確かめた日」「Windows の版」「ZIP の照合用の値」「環境 (実際のパソコン、仮想マシン、Windows サンドボックス)」、下に「確かめること / 結果 (よい・違った・確かめていない) / 気づいたこと」の表。 Windows の版ごとに 1 つ使う
- **ビルドに使われた版を特定する手順**: `package` のジョブの記録の `Set up job` にある `Image:`・`Version:` と、`Included Software:` のリンクから、その版の一覧を開く。 Visual Studio は製品名と年の版、Windows SDK は一覧の版を見る。 SDK が複数並ぶときは、Rust のリンクの仕組みが選ぶ規則 (実装のときに、rustc の使う探し方のソースか文書で確かめる) を書き、決めきれないときは、並ぶ版のすべての条項を確かめる。 条項は、ADR 0052 の「条件と出典」に挙げた文書で読み、確かめた版の表と比べる
- **各検証項目を確かめる方法**: D1・D2・D5・D6・D9 は feature doc の文との機械的な照合と、リンク先の存在。 D3 は 10 の項目と表の照合。 D4 は、手順書のコマンドを書いてあるとおりに動かす (タグ、公開、削除を除く) ことと、#286 の手での実行の記録。 D7 は `MSI`・`証明書`・`インストーラー`・`cargo-wix` の検索。 D8 は差分。 D10 は、#286 の手での実行 (51272066643) の記録で、書いた手順をたどって版が分かること

## 前の Issue からの申し送り (手順書に書く)

- `build-package.ps1` を Ctrl+C で止めると、終了コードが 0 になることがある。 止めたときは、終了コードで成功と判断しない (ZIP は残らない)
- `test-package.ps1` は `dist/` の ZIP を作り直す。 `test-package.ps1`・`test-release-scripts.ps1`・`test-release-workflow.ps1` は CI で流れないので、対象のスクリプトとワークフローを変えた PR では手元で流す
- 同じタグの下書きが残っていると、やり直しても失敗する。 途中で取り消したときなどに下書きが残りうる (ADR 0052 の「残りうるもの」)
- タグは 1 つだけを送る。 4 つ以上をまとめて送ると、ワークフローが動かない
- タグの実行は、全体で約 12 分かかった (2026-12-23 の試験)

## Review Focus

- 手順の順番どおりに行うと、公開の前に下書きの確認が必ず入る
- 途中で失敗した人が、`## うまくいかないとき` だけを見て戻れる
- 公開の後に、タグや ZIP を差し替える手順がどこにもない
- 試しの ZIP と本番の ZIP を取り違えない (同じ名前になる)
- まだリリースがないときに README を読んだ人が、次にどうすればよいか分かる

---

### Task 1: 文書

**Files:**
- Create: `docs/release.md`
- Modify: `README.md`、`CLAUDE.md`、`docs/tech-spec.md`、`docs/tech-stack.md`

- [ ] **Step 1: `docs/release.md` を書く** (10 項目、実機の確認の表と決まり、結果を書く形、申し送り)
- [ ] **Step 2: 手順書のコマンドを、書いてあるとおりに動かす**。 タグ、公開、削除を伴うものは動かさず、名前と引数を文書かヘルプで確かめる。 D10 の版の調べ方は、実際の記録でたどる
- [ ] **Step 3: README の 2 つの節と `## ドキュメント` の表を直し、feature doc の文と機械的に照合する**
- [ ] **Step 4: `CLAUDE.md`、`docs/tech-spec.md`、`docs/tech-stack.md` を、feature doc の `### ほかの文書` の表のとおりに直す**
- [ ] **Step 5: D1〜D10 を確かめ、すべての相対リンクの先があることを見る。 `pwsh scripts/check-adr.ps1` を流す**
- [ ] **Step 6: コミット** `docs: 入手方法と公開の手順を書く (#287)`
