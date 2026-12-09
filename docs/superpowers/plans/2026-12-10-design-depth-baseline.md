# 設計ステージの記述深度の基準 実装計画 (Issue #3)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `docs/rules/design-depth.md` を新設し、workflow-1・workflow-2・spec-writer.md・spec-reviewer.md をこの基準に合わせる。

**Architecture:** 規約文書とエージェント定義 (Markdown) だけの変更。5 ファイルは相互参照し、検証コマンドが複数ファイルをまたぐため 1 タスクで変更する。

**Tech Stack:** Markdown、PowerShell 7 (検証コマンド)

**Spec:** [f008 feature doc](../specs/2026-12-10-f008-design-depth-baseline.md)、[design doc](../specs/2026-12-10-design-depth-baseline-design.md)。定める内容は f008 の `## 変更内容`、内容の詳細は design doc の `## 設計` を正とする。

## Global Constraints

- 変更するのは `docs/rules/design-depth.md` (新規)、`docs/rules/workflow-1-design-stage.md`、`docs/rules/workflow-2-implementation-stage.md`、`.claude/agents/spec-writer.md`、`.claude/agents/spec-reviewer.md` の 5 ファイルだけ
- f008 の `### 規約に含める字句` (S1〜S10) の字句を、指定した範囲にそのまま含める。`(A)〜(D)` の `〜` は U+301C
- 既存の見出しの名前を変えない。検証コマンドの `Sec` が使う範囲 (S4〜S9 の各節) の中に、その節と同じかそれより上の階層の見出しを新しく足さない (足すと範囲が途中で切れる)
- workflow-2 の `## Issue ごとの手順(順序厳守・スキップ禁止)` の中で、行頭が `数字. ` の行を手順の番号付き行以外に足さない (`Step` が誤認する)
- design-depth.md の内容は他の 4 ファイルに複製せず、`design-depth.md)` で終わる Markdown リンクで参照する
- 文体は既存の規約に合わせる (だ・である調ではなく「〜する」調、文中の安易な強調なし)

## Review Focus

- `Sec` の範囲切れ: 対象節に `###` などを足して V3・V5・V7〜V11 の字句が範囲外に落ちる → V1〜V13 の実行で確かめる
- `本番コードの関数で計算` が workflow-1・spec-writer.md・spec-reviewer.md に残る (旧観点 7 の文や条件 5 の段落の書き残し) → V4
- 既存の規約との矛盾: spec-reviewer.md の旧「迷ったら要修正」の段落や、workflow-1 の「補う対象は 4 項目に限る」が新しい定めと食い違ったまま残る → タスクレビューで確かめる
- 計画送りの記録経路が、CLAUDE.md の原則 3 (オーケストレーターは feature doc を直接編集しない) と矛盾する書き方になる → タスクレビューで確かめる
- design-depth.md の表の行が `| 挙動 |` などで始まらない (先頭の空白、太字など) → V2

## 実装計画で決めること への回答

feature doc (と Issue #3 本文) の `## 実装計画で決めること` の 5 項目への回答。(A)〜(D) に関わる項目はなかった。

1. 文面の言い回しと配置: design-depth.md 以外の 4 ファイルでは新しい見出しを作らず、既存の節の箇条または段落に加える。spec-reviewer.md の計画送りと再レビューは `## 合格基準` の中の段落と箇条として加え、`## 出力形式` には計画送りの区分の列挙を加える
2. design-depth.md の構成: `# 設計ステージの記述深度の基準`、`## 判定テスト`、`## 書く範囲と書かない範囲` (`### design doc`、`### feature doc`)、`## feature doc のテストの書き方`、`## 実装計画で決めること 節`、`## 分量の目安`、`## 較正例`
3. 較正例: 出典 `docs/thoughts/2026-12-10-phase1-per-feature-review-calls.md` から次の 12 行。列は「項目 | 分類 | 理由」とし、分類のセルは `設計` か `計画` だけを書く
   - 設計: f004 再生中の出力レート変化は開き直さず一時リサンプル ((A) 音切れ)、f004 リサンプラーの遅延を補償 (方針のみ。(A) トラックがずれて聞こえる)、f003 24 bit を 32 bit コンテナに入れた WAV を受け付ける ((A))、f005 数値入力は厳密な 10 進数 ((A))、f006 未知のキーは無視 ((B))、f006 同じフォルダの保存と開くを直列化 (方針のみ。(B))、f007 不正なセッションフォルダは触らない ((D) 非破壊)、f004・f005・f006 入力の版番号のカウンターを f004 に置く ((C) マージ順)、f002 deny.toml の targets を x86_64-pc-windows-msvc に限る (規約・CI の feature。(A) の読み替えでライセンス検査の判定結果が変わる)
   - 計画: f004 コールバックのバッファ上限 16384 フレーム (内部値)、f003 ホイールの 40 px ごとの量子化 (操作感の調整値)、f007 最小化中の判定間隔 (見える違いがない)
4. 差し戻しの間の worktree: 実装用 worktree は残す。`approved` が付き直した後、`git fetch origin main` と `git rebase origin/main` で feature doc の修正を取り込み、ユーザーの実装指示を待たずに手順 2 で実装計画を作り直して訂正のコミットを積む (実装指示は差し戻し前に受けている)。これを workflow-2 の手順 2 の差し戻しの箇条に書く
5. 修正箇所の一覧の書式: 指摘ごとに `- <指摘の ID>: <ファイルのパスまたは Issue 番号> の <節や箇所>` の 1 行。これを workflow-1 の `### dispatch の方法` に書く

---

### Task 1: 基準の新設と 4 ファイルの改訂

**Files:**
- Create: `docs/rules/design-depth.md`
- Modify: `docs/rules/workflow-1-design-stage.md`、`docs/rules/workflow-2-implementation-stage.md`、`.claude/agents/spec-writer.md`、`.claude/agents/spec-reviewer.md`

**Interfaces:**
- Consumes: なし
- Produces: design-depth.md の見出し (上の回答 2)。他の 4 ファイルはここへリンクする

- [ ] **Step 1: 検証が失敗することを確かめる (RED)**

f008 の `## 検証コマンド` の前処理を PowerShell 7 で worktree のルートから 1 回実行し、同じセッションで V1〜V13 を実行する。
Expected: design-depth.md がないため V1〜V3・V5・V11・V13 は `False` を含み、V4 は先頭 3 行に `True` を含む (現行の workflow-1・spec-writer.md・spec-reviewer.md に字句がある)。f008 の期待値と一致しないことを確認する

- [ ] **Step 2: `docs/rules/design-depth.md` を作る**

上の回答 2 の構成で、f008 の `### design-depth.md (新規)` の 1〜6 を書く。内容は design doc の `### 深度の判定テスト` から `### 基準の置き場所と較正例` までに従う。書く範囲の表は design doc の 2 つの表をそのまま使う。較正例は上の回答 3 の 12 行。

- [ ] **Step 3: workflow-1 を改訂する**

f008 の `### workflow-1` の 7 項目を反映する。観点 7 の (b)(c) と本番コードの定義の文を置き換え、`本番コードの関数で計算` をファイルから消す。`### dispatch の方法` に修正箇所の一覧の書式 (回答 5) を書く。

- [ ] **Step 4: workflow-2 を改訂する**

f008 の `### workflow-2` の 6 項目を反映する。手順 2 の差し戻しの箇条に回答 4 を書く。旧観点 7 の本番コードの定義は手順 2 に置く。

- [ ] **Step 5: spec-writer.md と spec-reviewer.md を改訂する**

f008 の `### spec-writer.md` の 6 項目と `### spec-reviewer.md` の 10 項目を反映する。spec-reviewer.md の既存の「分類にも『迷ったら要修正』を適用すると…」の段落は残し、計画送りと矛盾しないようにする。

- [ ] **Step 6: 検証が通ることを確かめる (GREEN)**

Step 1 と同じ手順で V1〜V13 を実行する。
Expected: f008 の `## 検証コマンド` の表のとおり (V1 `True` 7 行、V2 8 行、V3 10 行、V4 `False` 3 行に続けて `True` 4 行、V5 5 行、V6 2 行、V7 3 行、V8 4 行、V9 6 行、V10 2 行、V11 4 行、V12 4 行、V13 3 行)

- [ ] **Step 7: コミットして V14 を確かめる**

```bash
git add docs/rules/design-depth.md docs/rules/workflow-1-design-stage.md docs/rules/workflow-2-implementation-stage.md .claude/agents/spec-writer.md .claude/agents/spec-reviewer.md
git commit -m "docs: 設計ステージの記述深度の基準を新設し、規約とエージェント定義を合わせる (#3)"
```

その後 V14 を実行する。
Expected: `.claude/agents/spec-reviewer.md`、`.claude/agents/spec-writer.md`、`docs/rules/design-depth.md`、`docs/rules/workflow-1-design-stage.md`、`docs/rules/workflow-2-implementation-stage.md` の 5 行だけ
