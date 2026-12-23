# 下書きのリリースを作るワークフロー Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 版のタグを push すると、検査とビルドを通った ZIP の付いた下書きのリリースができる。 タグを付けずに、同じ ZIP を作って試せる。

**Architecture:** 照合と変更点の取り出しは PowerShell のスクリプトに置き、手元で確かめる。 `release.yml` は、照合 → (検査、ZIP) → 下書き の 4 つのジョブをつなぐ。 書き込みの権限を持つ下書きのジョブは、リポジトリを取り出さず、成果物と `gh` だけを使う。

**Tech Stack:** GitHub Actions (`actions/*` だけ)、PowerShell 7、bash と `gh` (下書きのジョブ)。 依存クレートは足さない。

**Spec:** `docs/superpowers/specs/2026-12-22-f156-*.md` (Issue #286)、`docs/superpowers/specs/2026-12-22-phase3-release-design.md` の `### 版と変更点`・`### ワークフロー`

## Global Constraints

- 条件・名前・権限・失敗の扱いは、上の 2 つの文書を正とする
- `release.yml` で直接使うアクションは `actions/checkout@v7`、`actions/upload-artifact@v7`、`actions/download-artifact@v8` だけ
- 公開する操作 (`--draft=false` など) を、どこにも書かない。 書き込みの権限は、下書きのジョブだけ
- `ci.yml` には `workflow_call` だけを加える
- `${{ }}` で受けた値を、`run` の文に直接埋め込まない。 `env` で渡す
- **タグの push、ワークフローの実行、下書きの作成と削除は、ユーザーの確認を得てから、オーケストレーターだけが行う。** 実装者とレビュー担当は行わない
- PR の本文とコミットの文に、`Closes` など、Issue を閉じる言葉を書かない
- 文書とコメントは日本語、識別子は英語。 テストの期待値はリテラルで書く。 手元のパスとアカウント名を書かない
- コミットは `<種別>: <日本語の要約> (#286)`

## `## 実装計画で決めること` への答え

- **リリースの一覧**: `gh api --paginate "repos/$GH_REPO/releases?per_page=100"` で取り、`tag_name` がタグと完全に同じものを数える。 書き込みの権限のあるトークンなので、下書きも含まれる。 取れなければ、段が失敗する (「ない」とみなさない)
- **途中の失敗の後始末**: `trap` で行う。 作る前に取った一覧にない ID で、`tag_name` が同じ、下書き、作った人が `github-actions[bot]` のものだけを、`gh api -X DELETE …/releases/<ID>` で消す。 この呼び方はタグを消さない。 公開済みのものには触れない。 後始末に失敗したら、残った下書きの URL と、手で消すことを出す。 どの場合も段は失敗のままにする
- **外部のコマンドの失敗を見逃さない書き方**: `pwsh` の段は、先頭に `$PSNativeCommandUseErrorActionPreference = $true` を置く (`$ErrorActionPreference` は GitHub が `stop` にする)。 bash の段は、先頭に `set -euo pipefail` を置く。 パイプや `$( )` の中の失敗も、テストで見る
- **実行環境と時間の上限**: 照合は `windows-latest` で 10 分、ZIP は `windows-latest` で 30 分、下書きは `ubuntu-latest` で 10 分。 検査は `ci.yml` を呼ぶので、そこに従う
- **成果物を残す日数**: どれも 14 日。 同じ実行をやり直しても名前がぶつからないように `overwrite: true` を付け、ファイルがないときは失敗にする
- **W9 の、付ける途中の失敗**: 下書きの段の bash を `release.yml` から取り出し、偽の `gh` で動かして起こす (手元)。 仕様が GitHub で動かす場合を表の 6 つに限っているため、GitHub では起こさない
- **`concurrency`**: `release.yml` は `release-tag-${{ github.ref }}`、`cancel-in-progress: false`
- **版と `Cargo.lock` のずれ**: `cargo metadata --locked --format-version 1` の成否で見る。 `--no-deps` を付けるとずれを見ないので付けない
- **各検証項目を確かめる方法**: 次の表のとおり

| 検証項目 | 確かめるもの |
| --- | --- |
| W1・W2 | Task 3 の `v0.0.1` |
| W3・W4 | Task 1 の V1〜V9、Task 3 の `v0.0.2` |
| W5・W7 | Task 1 の L1〜L10、Task 3 の `v0.0.3` |
| W6 | Task 3 の `v0.0.4`・`v0.0.5` |
| W8 | マージの後の手での実行 |
| W9 | Task 2 の D4〜D9、Task 3 の `v0.0.1` のやり直し |
| W10・W11 | Task 2 の Y1〜Y6、Task 3 の実行の記録 |
| W12 | Task 3 の片付けと、マージの後の成果物の削除 |

## Review Focus

- タグの名前に、シェルで意味を持つ文字がある (`v$(…)` など): 実行されず、照合で失敗する
- 変更点の本文に、`` ` ``・`$`・`"`・先頭の `@` や `-` がある: 書いたとおりに下書きの本文になる
- 一覧が 100 件を超える: 古い下書きも見つける
- 下書きを作った直後の一覧に、まだ反映されていない: 作れたものを失敗とみなして消したり、残したりしない
- 後始末の途中でジョブが取り消される: 何が残りうるかを ADR に書く

---

### Task 1: 版の照合と、変更点の取り出し

**Files:**
- Create: `scripts/check-release-version.ps1`、`scripts/changelog-entry.ps1`、`scripts/test-release-scripts.ps1`、`CHANGELOG.md`

**Interfaces:**
- Produces:
  - `pwsh scripts/check-release-version.ps1 [-Tag <タグ>]` (位置の引数でもよい): 現在のフォルダのワークスペースを見る。 合格したら、標準出力に版だけを 1 行出し、終了コード 0。 違えば、何が違うかとすることを標準エラーに出して 1
  - `pwsh scripts/changelog-entry.ps1 <版> [-Path CHANGELOG.md]`: 本文を UTF-8 (BOM なし) で標準出力に出す。 改行は書いてあるとおり、最後は改行 1 つ
  - `pwsh scripts/test-release-scripts.ps1`: `V1 ok` / `V1 NG: 理由`

- [ ] **Step 1: テストを書く**。 一時フォルダに、外の依存のない小さなワークスペース (クレート 2 つ) を作って流す

| 番号 | 条件 | 期待 |
| --- | --- | --- |
| V1 | 版 1.2.3、タグ `v1.2.3` | 0。 標準出力は `1.2.3` だけ |
| V2 | タグを省く | 0。 同じ |
| V3 | タグ `v1.2.4`、`v1.3.3`、`v2.2.3` | 1 |
| V4 | タグ `1.2.3`、`V1.2.3`、`v1.2`、`v1.2.3-rc1`、`v1.2.3 `、`v01.2.3` | 1 |
| V5 | タグが空の文字 | 1 |
| V6 | `Cargo.lock` の版だけが古い。 タグありとなし | 1。 `Cargo.lock` は 1 バイトも変わらない |
| V7 | 1 つのクレートの版だけが違う。 タグありとなし | 1。 クレートの名前が出る |
| V8 | 版が `1.2.3-rc1`、`1.2.3+build`。 タグありとなし | 1 |
| V9 | `Cargo.toml` のないフォルダ | 1 |
| L1 | 項目が 3 つ (新しい順)。 最初、真ん中、最後 | それぞれの本文の全部。 前後の空行だけがない |
| L2 | 本文に `### ` の見出し、途中の空行、行頭と行末の空白、日本語、絵文字、`` ` ``・`$` | 1 バイトも違わない |
| L3 | 最後の項目の、最後の行に改行がない | 最後の行まで出る |
| L4 | 見出しがない。 `## 未公開` だけ | 1 |
| L5 | 同じ版の見出しが 2 つ | 1 |
| L6 | 本文が空、空白と改行だけ | 1 |
| L7 | `0.1.0` を探し、`0.1.01`・`10.1.0`・`0.1.0-rc1`・日付のない `## 0.1.0`・`### 0.1.0 (2027-01-01)` だけがある | 1 |
| L8 | コンソールの文字コードが 932、ファイルが CRLF | 日本語が化けず、改行は CRLF のまま |
| L9 | リポジトリの `CHANGELOG.md` | `## 未公開` がちょうど 1 つ。 使わない版 `0.0.0` では 1 |
| L10 | UTF-8 でないファイル | 1。 ファイルの名前と、することが出る |

- [ ] **Step 2: 失敗を見る → 2 つのスクリプトと `CHANGELOG.md` を書く → 通す**
- [ ] **Step 3: 本物のワークスペースで、`v0.1.0` に合格し `0.1.0` だけが出ることを見る**
- [ ] **Step 4: コミット** `build: 版の照合と変更点の取り出しを加える (#286)`

### Task 2: ワークフロー

**Files:**
- Create: `.github/workflows/release.yml`、`scripts/test-release-workflow.ps1`
- Modify: `.github/workflows/ci.yml` (`workflow_call:` だけ)、`docs/adr/0052-release-distribution.md` (`### GitHub の上での作り方と、下書きのリリース` の節)

**Interfaces:**
- Consumes: Task 1 の 2 つのスクリプト (上の約束のとおり)。 `scripts/build-package.ps1` (引数なし)、`scripts/check-package.ps1 <ZIP>`
- Produces: ジョブの ID は `verify`・`check`・`package`・`draft`。 成果物の名前は `changelog` (`changelog.md`) と `package` (ZIP と `.sha256`)

- [ ] **Step 1: `test-release-workflow.ps1` を書く**。 Y は YAML を読んで構造を見る。 D は `draft` の段の bash を `release.yml` から取り出し、偽の `gh` で動かす。 偽の `gh` は、作ったリリースと呼ばれた引数を一時フォルダに記録する

| 番号 | 条件 | 期待 |
| --- | --- | --- |
| Y1 | きっかけ | `v*` のタグの push と `workflow_dispatch` だけ |
| Y2 | 権限 | 全体と `verify`・`check`・`package` は `contents: read` だけ。 `draft` だけ `contents: write` |
| Y3 | `draft` の段 | `actions/download-artifact` のほかのアクションがない。 `actions/checkout` がない |
| Y4 | つなぎ方 | `check` と `package` は `verify` を待つ。 `draft` は 3 つを待ち、`github.event_name == 'push'` が条件 |
| Y5 | アクション | `actions/*` の決めた 3 つだけ。 キャッシュがない |
| Y6 | `ci.yml` | main との違いが `workflow_call:` の 1 行だけ。 `concurrency` の名前が重ならない |
| D1 | リリースがない | 下書きが 1 つ。 題 `Utattemix 0.0.1`、`--draft` と `--verify-tag`、ファイルは 2 つ、本文は `changelog.md` と同じ |
| D2 | 本文に `` ` ``・`$(…)`・`"`・先頭の `-` と `@` | そのまま |
| D3 | `.sha256` が合わない、ZIP がない | 作らずに失敗 |
| D4 | 同じタグの下書きがある、公開済みがある、2 ページ目にある | 何も変えずに失敗。 作成も削除も呼ばない |
| D5 | 一覧が取れない (最初の呼び出し、2 ページ目) | 作らずに失敗 |
| D6 | 下書きができた後、ファイルを付ける途中で失敗。 `gh` が下書きを自分で消す場合と残す場合 | どちらでも下書きが残らない。 タグを消す呼び出しがない |
| D7 | 作った後の確かめで、ファイルが 1 つ、または下書きでない | 失敗。 下書きだけを消し、公開済みになったものは消さない |
| D8 | 作っている間に、ほかの人の下書きが同じタグで現れる | 人の下書きは消さない |
| D9 | 後始末の削除が失敗 | 失敗のまま、残った下書きの URL と、することが出る |

- [ ] **Step 2: 失敗を見る → `release.yml` を書き、`ci.yml` に加える → 通す**。 actionlint を scratchpad に置いて流し、指摘がないことを見る (リポジトリには加えない)
- [ ] **Step 3: ADR 0052 に、ワークフローの形、権限の分け方、下書きまでにする理由、残りうるものを書く**
- [ ] **Step 4: コミット** `ci: 版のタグから下書きのリリースを作るワークフローを加える (#286)`

### Task 3: GitHub での試験と片付け (オーケストレーターが行う)

PR を作った後、**使うタグの一覧と片付け方を示してユーザーの確認を得てから**始める。 試験用のブランチは手元だけに作り、GitHub にはタグだけを push する。

- [ ] **Step 1: ユーザーの確認を得る**
- [ ] **Step 2: feature doc の表の 6 つの場合を動かす** (`v0.0.1`、そのやり直し、`v0.0.2`〜`v0.0.5`)。 `v0.0.1` の成功を見てから、残りを送る。 タグは 1 つずつ別の `git push` で送る (4 つ以上をまとめて送ると、ワークフローが動かない)。 下書きの本文は、改行を LF にそろえて比べる
- [ ] **Step 3: 片付ける**。 下書き、タグ (GitHub と手元)、手元のブランチ、成果物、試験のタグの範囲にできた Actions のキャッシュ (`ci.yml` の rust-cache が保存する)
- [ ] **Step 4: 片付いたことを一覧で確かめ、結果を PR に書く**
- [ ] **Step 5: マージの後、手での実行を 1 回動かして W8 を確かめ、成果物を消し、Issue に書いてから閉じる**
