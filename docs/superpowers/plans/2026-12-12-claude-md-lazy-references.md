# CLAUDE.md の参照を必要なときに読む形にする 実装計画

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `CLAUDE.md` の `@docs/...` 10 か所を、読む条件付きの通常のリンクに置き換える。

**Architecture:** 変更は `CLAUDE.md` の 1 ファイルだけ。 検証はリポジトリにファイルを足さず、本計画に書いた PowerShell のコマンドで行う (feature doc の V9 が差分を `CLAUDE.md`・実装計画・判断記録に限るため)。

**Tech Stack:** Markdown、PowerShell 7

**Spec:** [feature doc f040](../specs/2026-12-12-f040-claude-md-lazy-references.md)、[design doc](../specs/2026-12-12-claude-md-lazy-references-design.md)、Issue #67

## Global Constraints

- 参照先の 9 ファイル (`docs/spec.md`、`docs/tech-stack.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/test-audio.md`、`docs/rules/workflow-1-design-stage.md`、`docs/rules/workflow-2-implementation-stage.md`、`docs/rules/subagent-dispatch.md`、`docs/rules/advisor-usage.md`) と `.claude/` は変えない
- `CLAUDE.md` の中で変えるのは、下の Task 1 の表の 11 行だけ。 ほかの行は 1 文字も変えない
- コミットメッセージは `<種別>: <要約>` で、要約は日本語

## Review Focus

- `## 関連ドキュメント` の 5 項目で、リンクの後ろの説明・条件の文 (全角コロン `：` 以降) が 1 文字でも変わること → V5 の比較で確かめる
- 再発防止の一文の `@` がコードスパンから外れ、それ自体がインポートとして読まれること → V2 で確かめる
- リンクの表示文字列とリンク先がずれる、または存在しないパスを指すこと → V3 で確かめる
- 判定の基準の文 (`判定: 新しい機能・変更の相談を受けたら…この判定に従う`) が書き換わること → V6 で確かめる
- 改行コードや末尾の改行が変わり、差分が全行に及ぶこと → V9 の `git diff --stat` で確かめる

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| `## ライセンス` の箇条に書き足す読む条件の文面 | 「依存ライブラリや同梱するモデルのライセンスを判断するときに読む。」を箇条の末尾に足す |
| `判定:`・dispatch の失敗・advisor の箇所の文面と組み込み方 | どれも既存の文の後ろに、別の文として足す (既存の文は変えない)。 文面は Task 1 の表のとおり |
| 再発防止の一文を置く節と位置 | `## 関連ドキュメント` の「必要になったときに読むこと。」の直後に、空行を挟んで段落として置く |
| V1〜V10 を確かめる手段 | V1〜V9 は Task 1 の Step 1 の PowerShell スクリプト。 V10 はマージ後に新しいセッションで `/context` を開き、Memory files に 9 つの参照先が出ないことを手作業で確かめる (Task 2) |

---

### Task 1: CLAUDE.md の `@` インポートをリンクに置き換える

**Files:**
- Modify: `CLAUDE.md` (9、14、16〜20、82〜83、85、123、127 行目)

**Interfaces:**
- Consumes: なし
- Produces: なし

置き換え後の行 (文面はこのとおりにする。 左は現在の行番号):

| 行 | 置き換え後 |
| --- | --- |
| 9 | `- 依存ライブラリと同梱するモデルは、MIT で配布できるライセンスのものに限る。判断基準は [docs/tech-stack.md](docs/tech-stack.md) の「ライセンス」を参照。 依存ライブラリや同梱するモデルのライセンスを判断するときに読む。` |
| 14 の後 | 14 行目「必要になったときに読むこと。」は変えず、その後ろに空行と次の 1 行を足す: ``CLAUDE.md では `@` インポートを使わず、通常のリンクで参照する。 `@` の直後にパスを書くと、セッション開始時に参照先の全文が読み込まれるため。`` |
| 16 | `- [docs/spec.md](docs/spec.md) ：機能仕様。機能を実装・変更するときに読む。` |
| 17 | `- [docs/tech-stack.md](docs/tech-stack.md) ：技術スタックとライブラリ選定基準。依存ライブラリを追加・変更するときに読む。` |
| 18 | `- [docs/tech-spec.md](docs/tech-spec.md) ：` + 現在の `：` 以降の文をそのまま |
| 19 | `- [docs/glossary.md](docs/glossary.md) ：` + 現在の `：` 以降の文をそのまま |
| 20 | `- [docs/test-audio.md](docs/test-audio.md) ：` + 現在の `：` 以降の文をそのまま |
| 82 | `- 設計ステージ: [docs/rules/workflow-1-design-stage.md](docs/rules/workflow-1-design-stage.md)` |
| 83 | `- 実装ステージ: [docs/rules/workflow-2-implementation-stage.md](docs/rules/workflow-2-implementation-stage.md)` |
| 85 | 現在の行の末尾に ` どちらのステージかを判定したら、着手前に該当する規約のファイルを Read する。` を足す (現在の文は句点なしで終わっているので、先に `。` を足してから半角空白で続ける) |
| 123 | `@docs/rules/subagent-dispatch.md` を `[docs/rules/subagent-dispatch.md](docs/rules/subagent-dispatch.md)` に変え、行末に ` dispatch が失敗したときに subagent-dispatch.md を読む。` を足す |
| 127 | `@docs/rules/advisor-usage.md` を `[docs/rules/advisor-usage.md](docs/rules/advisor-usage.md)` に変え、行末に ` advisor を呼ぶかを判断する前に advisor-usage.md を読む。` を足す |

- [ ] **Step 1: 検証スクリプトを実行して失敗を確かめる (RED)**

worktree のルートで PowerShell から実行する。 期待値は literal で書いてあり、本番の文書から計算しない。

```powershell
[Console]::OutputEncoding = [Text.Encoding]::UTF8  # git show の日本語を化けさせない
$t = Get-Content CLAUDE.md -Raw -Encoding utf8
$orig = git show origin/main:CLAUDE.md
$r = [ordered]@{}
# V1: @docs/ が 0 件
$r.V1 = ([regex]::Matches($t, '@docs/')).Count -eq 0
# V2: コードブロックとコードスパンを除いた本文に、直後にパスが続く @ が 0 件
$s = [regex]::Replace($t, '(?s)```.*?```', '')
$s = [regex]::Replace($s, '`[^`\r\n]*`', '')
$r.V2 = ([regex]::Matches($s, '@[\w.~/\\-]')).Count -eq 0
# V3: docs/ へのリンクが 10 件、表示文字列とリンク先が同じ、ファイルが存在、元の @docs の並びと同じ
$links = [regex]::Matches($t, '\[(docs/[^\]]+)\]\((docs/[^)]+)\)') | % { ,@($_.Groups[1].Value, $_.Groups[2].Value) }
$before = [regex]::Matches(($orig -join "`n"), '@(docs/\S+?\.md)') | % { $_.Groups[1].Value }
$expected = @('docs/tech-stack.md','docs/spec.md','docs/tech-stack.md','docs/tech-spec.md','docs/glossary.md','docs/test-audio.md','docs/rules/workflow-1-design-stage.md','docs/rules/workflow-2-implementation-stage.md','docs/rules/subagent-dispatch.md','docs/rules/advisor-usage.md')
$r.V3 = ($links.Count -eq 10) -and (@($links | ? { $_[0] -ne $_[1] -or -not (Test-Path $_[1]) }).Count -eq 0) -and ((($links | % { $_[1] }) -join ',') -eq ($expected -join ',')) -and (($before -join ',') -eq ($expected -join ','))
# V4・V6・V7: 読む条件の文がある
$r.V4 = $t.Contains('依存ライブラリや同梱するモデルのライセンスを判断するときに読む。')
$r.V6 = $t.Contains('この判定に従う。 どちらのステージかを判定したら、着手前に該当する規約のファイルを Read する。') -and $t.Contains('判定: 新しい機能・変更の相談を受けたら設計ステージ、 GitHub Issue の実装依頼を受けたら実装ステージ。 規約文書 (`docs/rules/`) とエージェント定義・スキル (`.claude/`) の変更もこの判定に従う')
$r.V7 = $t.Contains('dispatch が失敗したときに subagent-dispatch.md を読む。') -and $t.Contains('advisor を呼ぶかを判断する前に advisor-usage.md を読む。')
# V5: 関連ドキュメントの 5 項目の「：」以降と節の頭の文が変更前と同じ
$tail = { param($lines) $lines | ? { $_ -match '^- .*(spec|tech-stack|tech-spec|glossary|test-audio)\.md.* ：' } | % { $_.Substring($_.IndexOf(' ：')) } }
$r.V5 = (((& $tail $orig) -join "`n") -eq ((& $tail ($t -split "`r?`n")) -join "`n")) -and (@(& $tail $orig).Count -eq 5) -and ($t -match '## 関連ドキュメント\r?\n\r?\n必要になったときに読むこと。\r?\n')
# V8: 再発防止の一文があり、@ がコードスパンに入っている
$r.V8 = $t.Contains('CLAUDE.md では `@` インポートを使わず、通常のリンクで参照する。')
# V9: 差分のファイルが CLAUDE.md・実装計画・判断記録だけ
$files = git diff --name-only origin/main...HEAD
$r.V9 = @($files | ? { $_ -ne 'CLAUDE.md' -and $_ -notlike 'docs/superpowers/plans/*' -and $_ -notlike 'docs/thoughts/*' }).Count -eq 0
$r
```

Expected (変更前): V1・V3・V4・V6・V7・V8 が `False`。 V2 も `False` (`@docs/...` が 10 件あるため)。 V5 と V9 は変更前から `True` でよい (変えてはいけないものの検査のため)。

- [ ] **Step 2: Task 1 の表のとおりに `CLAUDE.md` の 11 行を変える**

表にない行は変えない。 ファイルの改行コードと末尾の改行は今のまま保つ。

- [ ] **Step 3: 検証スクリプトを実行して成功を確かめる (GREEN)**

Step 1 のスクリプトを、変更をコミットした後にもう一度実行する (V9 はコミット間の比較のため)。
Expected: V1〜V9 がすべて `True`。

あわせて次を実行する。
```powershell
git diff --stat origin/main...HEAD -- CLAUDE.md
```
Expected: `1 file changed, 13 insertions(+), 11 deletions(-)` (11 行の置き換えと 2 行の追加。 全行が変わる数字なら改行コードが変わっている)。

- [ ] **Step 4: コミット**

```powershell
git add CLAUDE.md
git commit -m "docs: CLAUDE.md の @ インポートを読む条件付きのリンクに置き換える"
```
帰属行は実行するエージェント自身のセッションの指定に従って付ける。 Step 3 の検証はこのコミットの後に実行する。

---

### Task 2: マージ後のセッション開始時の読み込みを確かめる (V10、検証のみ)

- [ ] **Step 1:** PR のマージ後、main のチェックアウトで新しい Claude Code のセッションを始め、`/context` を開く。
Expected: Memory files に `CLAUDE.md` (プロジェクトとユーザーのグローバル) だけが出て、9 つの参照先のファイルが出ない。 Memory の量が約 60K トークンから数千トークンに減る。

この確認はユーザーの手元のセッションでしか行えないため、オーケストレーターは完了報告で未確認の項目としてユーザーに依頼する。
