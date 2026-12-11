# f026 Phase 2 round 1 の文書の更新 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Phase 2 round 1 の設計を CLAUDE.md・tech-spec・glossary に反映し、tech-spec からの変更を ADR 0027 と ADR 0021・0009 の追記に残す (Issue #69)。

**Architecture:** 文書だけを変える。 設計の正本は design doc、各文書のどこをどう変えるかの正本は feature doc。 コード (`crates/`) と `docs/spec.md` は変えない。

**Tech Stack:** Markdown、PowerShell (検査コマンド)。

**Spec:**
- feature doc: `docs/superpowers/specs/2026-12-12-f026-phase2-round1-docs.md`
- design doc: `docs/superpowers/specs/2026-12-12-phase2-analysis-display-design.md` (`## 設計`、`## 検討した代替案`)

## Global Constraints

- 文書の書き方は既存の各文書の文体 (である調、`。 ` の後の半角空白、強調 `**` を本文中に使わない) に合わせる
- 変更するファイルは `CLAUDE.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/` 配下だけ (D8)
- tech-spec の各節の記述は design doc の `## 設計` の該当節と矛盾しないこと (D3)
- ADR の番号は 0027 (作業開始時点で `docs/adr/` の最大は 0026)

## Review Focus

- CLAUDE.md の Phase 表で、Phase 2 以外の行や `## 守るべき原則` などほかの節を誤って変えていないか (D2) → Task 1 の検証で `git diff` の対象行を確かめる
- tech-spec の `### 音符（Note）` の構造体の例が design doc の `### 解析結果の持ち方` と食い違っていないか (`center` が中心音高そのもの、round 1 の層は `base` と `manual`) → Task 1 の Step で design doc と突き合わせる
- tech-spec の書き換えた節に ADR へのリンクが抜けていないか (D6)
- glossary の既存の 3 行を「加える」のではなく「改める」こと (重複行を作らない) (D5)
- ADR 0021・0009 の既存の記述を消していないか (D6)

## 実装計画で決めること への回答

- 文面: tech-spec・glossary・ADR の文面は Task 1 の実装者が書く。 内容は feature doc の表と design doc の該当節に従い、本計画の Step の要件を満たすこと
- Phase 2 の行に 3 つを加える位置: 「ピッチカーブ編集、」の直後に「揺れの量の調整、削除 (無音化)、複数選択、」を挿入する。 結果の行は次のとおり (literal):
  `| Phase 2: ピッチ編集 | ピッチ解析 (音符分割に使う発音検出を含む)、ピッチカーブと音符の表示、音高変更、分割・結合、ピッチカーブ編集、揺れの量の調整、削除 (無音化)、複数選択、お手本なしのピッチ補正 (キーは手で選ぶ)、ガイドの ①-1・①-3 (ピッチだけ)・①-4 |`
- glossary の区分: 音符・解析結果のデータ型 (`NoteId`、`VocalAnalysis`、`AnalysisFrames`、`FrameClass`、`AnalysisHash`、`OutputSpan`、`ExpressionTag`、`AnalyzedNote`、`F0Track`、`Document::with_track_analysis`、`Note::has_manual_edit`) は `## 音高`、解析の処理 (`F0Estimator`、`Pyin`、`AnalysisProgress`、`analyze_vocal`、`VocalAnalysisOutput`、`group_phrases`、`Stft`、`hann`) は新しい区分 `## 解析` を `## 補正` の前に作って置く。 `Session::analysis_frames`・`Session::insert_analysis_frames`、`encode_analysis_frames`・`decode_analysis_frames`・`analysis_hash`、`JobKind::Analyze`、`worker pool`、`reanalyze` は `## プロジェクト`、`vocal_editor_target` は `## 画面`
- 検証の手段: 下の Task 1 の Step 6・7 のコマンドと目視

---

### Task 1: CLAUDE.md・tech-spec・glossary・ADR を書き換える

**Files:**
- Modify: `CLAUDE.md` (58 行の `現在の Phase`、63 行の Phase 2 の行)
- Modify: `docs/tech-spec.md` (feature doc の `### tech-spec.md の書き換え` の表の 10 節)
- Modify: `docs/glossary.md`
- Create: `docs/adr/0027-phase2-round1-analysis-model-and-worker-pool.md`
- Modify: `docs/adr/0021-onset-detection-and-timing-layers.md` (末尾に追記)
- Modify: `docs/adr/0009-resampler-location.md` (末尾に追記)

**Interfaces:**
- Consumes: なし
- Produces: glossary の名前 (後続の f027〜f032 が使う)。 ADR 0027 (後続の feature doc と tech-spec がリンクする)

- [ ] **Step 1: CLAUDE.md を書き換える**

`現在の Phase：1` を `現在の Phase：2` にし、Phase 2 の行を上の「実装計画で決めること への回答」の literal の行に置き換える。 ほかの行は変えない。

- [ ] **Step 2: ADR 0027 を書き、ADR 0021・0009 に追記する**

`docs/adr/README.md` のテンプレートに従う。 0027 の冒頭のメタ情報に `- 対象クレート: なし` を含め、背景・選択肢・決定・理由・影響と扱いの節を持つ (ADR 0017〜0023 の書式に合わせる)。 内容は feature doc の `### ADR` の表の「tech-spec の記述」→「変更後」。 理由には design doc の `## 設計` の該当節 (`### 解析結果の持ち方`、`### 保存形式の版 2`、`### 解析のジョブ`) と `## 検討した代替案` を書く。 ADR 0021 と 0009 には、既存の本文を残したまま末尾に `## 追記 (2026-12-12)` の節を加え、feature doc の `### ADR` の箇条のとおりの内容を書く。

- [ ] **Step 3: tech-spec を書き換える**

feature doc の `### tech-spec.md の書き換え` の表の 10 行を、それぞれの節に反映する。 各節の内容は表の「書き換える内容」を design doc の「design doc の節」から写して書き、書き換えた各節に出典の ADR (0027、必要に応じて 0018〜0021・0023・0026・0009) へのリンクを置く。 `## クレート構成` の表は、vox-dsp・vox-analysis の状態を「Phase 2 で作成」、依存を vox-dsp: rustfft・realfft、vox-analysis: vox-dsp・vox-model・rayon とし、vox-core の依存に rayon を加える。 リサンプルの箇条は「round 1 では vox-engine の内部に置いたままとし、round 2 で再生経路をセグメント化するときに vox-dsp へ移す」とする。

- [ ] **Step 4: glossary を書き換える**

feature doc の `### glossary.md の書き換え` の表の 25 行を、上の区分に従って加える。 意味の欄は design doc の定義から書く。 既存の「解析値・自動補正値・手動値」と「タイミングの層」の行に、round 1 は `base` と `manual` だけを持つことを加え、「中心音高」の行を、中心音高そのものの層である意味に改める (行を新しく足さず、既存の行を書き換える)。

- [ ] **Step 5: design doc と突き合わせる**

tech-spec の `### 音符（Note）` の構造体の例と箇条を design doc の `### 解析結果の持ち方` と、`## 永続化` を design doc の `### 保存形式の版 2`・`### 解析結果のファイル` と、`## スレッド設計` を `### 解析のジョブ` と読み比べ、矛盾がないことを確かめる。

- [ ] **Step 6: 検査コマンドを実行する**

Run (PowerShell):
```powershell
Select-String -Path CLAUDE.md -Pattern '現在の Phase：2' | Measure-Object | % Count
Select-String -Path CLAUDE.md -Pattern '揺れの量の調整、削除 \(無音化\)、複数選択' | Measure-Object | % Count
foreach ($n in 'NoteId','VocalAnalysis','AnalysisFrames','FrameClass','AnalysisHash','OutputSpan','ExpressionTag','F0Estimator','Pyin','AnalysisProgress','analyze_vocal','VocalAnalysisOutput','group_phrases','F0Track','AnalyzedNote','Stft','hann','Document::with_track_analysis','Note::has_manual_edit','Session::analysis_frames','Session::insert_analysis_frames','encode_analysis_frames','decode_analysis_frames','analysis_hash','JobKind::Analyze','worker pool','reanalyze','vocal_editor_target') { if (-not (Select-String -Path docs/glossary.md -SimpleMatch -Pattern "``$n``" -Quiet)) { "MISSING $n" } }
Select-String -Path docs/adr/0027-*.md -SimpleMatch -Pattern '- 対象クレート: なし' | Measure-Object | % Count
Select-String -Path docs/tech-spec.md -Pattern 'adr/0027' | Measure-Object | % Count
pwsh scripts/check-adr.ps1
git diff --name-only origin/main...HEAD
git diff --name-only
```
Expected:
- 1 行目・2 行目・4 行目: `1`
- glossary の行: `MISSING` の出力がない
- 5 行目: 1 以上
- `check-adr.ps1`: 最後の行が `True`
- `git diff --name-only` の 2 つ (コミット前は後者): `CLAUDE.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/...` と、計画ファイル `docs/superpowers/plans/2026-12-12-phase2-round1-docs.md` だけ。 `crates/` と `docs/spec.md` がない (D8)

- [ ] **Step 7: 差分を目視する**

`git diff -- CLAUDE.md` で変わった行が 58 行と 63 行だけであること (D1・D2)、`git diff -- docs/adr/0021-onset-detection-and-timing-layers.md docs/adr/0009-resampler-location.md` で削除行がないこと (D6) を確かめる。

- [ ] **Step 8: コミットする**

```bash
git add CLAUDE.md docs/tech-spec.md docs/glossary.md docs/adr/
git commit -m "docs: Phase 2 round 1 の設計を CLAUDE.md・tech-spec・glossary と ADR に反映する"
```
帰属行は実行するエージェント自身のセッションの指定に従う。
