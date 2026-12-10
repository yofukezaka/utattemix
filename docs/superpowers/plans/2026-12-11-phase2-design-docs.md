# Phase 2 準備の設計を tech-spec・glossary・CLAUDE.md と ADR に反映する 実装計画 (Issue #23)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** design doc の合意要件 3〜11 の設計と、Phase 1 で tech-spec から変えた点を、`docs/tech-spec.md`・`docs/glossary.md`・`CLAUDE.md` に反映し、ADR 0017〜0023 と ADR 0014 の追記を書く。

**Architecture:** 文書 (Markdown) だけの変更。 tech-spec の各節が ADR にリンクし、検証コマンドが複数のファイルをまたぐため、1 タスクで変更する。 文面の中身は design doc の `## 設計` と `## 検討した代替案` を正本とし、本計画は配置・ファイル名・検証コマンドが確かめる字句を決める。

**Tech Stack:** Markdown、PowerShell 7 (検証コマンド)

**Spec:** [f012 feature doc](../specs/2026-12-11-f012-phase2-design-docs.md)、[design doc](../specs/2026-12-11-phase2-preparation-design.md)。 書き換える節と内容は f012 の `## 実装範囲` の 4 つの表、設計の中身は design doc の `## 設計` を正とする。

## Global Constraints

- 変更するのは `docs/tech-spec.md`、`docs/glossary.md`、`CLAUDE.md`、`docs/adr/0014-track-offset.md` (追記だけ)、`docs/adr/0017-*.md`〜`docs/adr/0023-*.md` (新規) だけ。 `crates/`、`docs/spec.md`、`docs/rules/`、`.claude/` は変えない
- 合意要件 12〜17 (ログ、永続化の整理、型の載せ替え、ジョブ基盤、GUI の骨組み、テスト基盤) による変更は書かない。 f013〜f018 の PR で合わせる
- 合意要件 2 の 4 項目の細目 (解析結果のファイルの形式、クロスフェードの長さ、LRU の容量など) は決めず、書かない
- CLAUDE.md は `## リリース段階` の表の Phase 2 と Phase 3 の行だけを変える。 `現在の Phase：1` とほかの節は変えない
- tech-spec の冒頭の「変えた場合は理由を `docs/adr/` に残す」は残す
- 文体は既存の文書に合わせる (「〜する」調。 文中の安易な強調 `**…**` を使わない。 句点の後に半角空白を置く書き方は、そのファイルの既存の書き方に合わせる)
- コード上の名前は英語、説明は日本語。 新しい名前は design doc の `## 設計` の名前をそのまま使う (`SourceFrame`、`SourceRange`、`TrackFrame`、`FrameCount`、`FrameOffset`、`Seconds`、`Cents`、`TrackTimebase`、`Phrase`、`TimingLayers`、`TimeAxis`、`LaneAxis`、`PitchAxis`、`PitchEditor`、`SelectionState`)
- 個人のパスや手元の音源の名前を書かない (公開リポジトリ)

## Review Focus

- tech-spec に、design doc の `## 設計` と矛盾する記述や、design doc にない新しい決定 (数値、形式) が紛れ込む → タスクレビューで design doc と突き合わせる
- 再生中の切り替えのクロスフェードの記述から「新旧で中身が変わったセグメントだけ」の限定が落ち、未編集のサンプルに触れると読める → D8 を目視で確かめる
- 旧記述の書き残し (「クリップごと」、プロジェクトの中の `cache/`、「次のセグメント境界」、anyhow で集約、`Viewport` 1 つ) → V5・V7・V8 と目視
- glossary の `SelectionState` と補正の部分適用 `selection` が混同される書き方になる → V12 と目視
- ADR の「理由」が design doc の `## 検討した代替案` と食い違う、または既存の ADR 0014 の記述を書き換えてしまう → V11 と `git diff` の目視

## 実装計画で決めること への回答

| 項目 | 決定 |
| --- | --- |
| 書き換え後の文面と配置 | 節ごとに書く内容は Task 1 の Step 3〜5 のとおり。 文面は実装者が design doc を読んで書き、V1〜V14 が確かめる字句を必ず含める |
| `## 全体構成` の図 | 図にはまだ作っていないクレート (vox-dsp、vox-analysis、vox-separator) を残し、名前の後ろに `（未作成）` を付ける。 図の下に、どの Phase で作るかを 1 文で書く。 `## クレート構成` の表には「状態」の列を加え、`Phase 1 で作成` か `未作成` を書く |
| `Phrase`・`TimingLayers` の区分 | `Phrase` は `## 音高` の `Note` の行の次、`TimingLayers` は `## 補正` の「解析値・自動補正値・手動値」の行の次に置く |
| ADR 0017〜0023 の文面 | ファイル名は Step 2 の表。 書式は ADR 0014 と同じ (`# NNNN: 題`、`- 日付: 2026-12-11`、`- 対象クレート: なし`、`- 状態: 採用`、`## 背景`・`## 選択肢`・`## 決定`・`## 理由`・`## 影響と扱い`)。 中身は f012 の `### ADR` の表と design doc |
| 検証項目を確かめる手段と期待値 | `## 検証コマンド` の V1〜V14 (PowerShell 7) と、タスクレビューでの目視。 対応は同節の表 |

## 検証コマンド

リポジトリのルートで PowerShell 7 から実行する。 `C` は、ファイルの中でパターンに一致する行の数を返す。

```powershell
function C($Path, $Pattern) { @(Select-String -LiteralPath $Path -Pattern $Pattern -CaseSensitive).Count }
```

| ID | コマンド | 期待値 | 検証項目 |
| --- | --- | --- | --- |
| V1 | `C docs/tech-spec.md '音符分割の内部'` | 2 以上 | D1 |
| V2 | `C docs/tech-spec.md '発音位置の表示と修正'` | 1 以上 | D1 |
| V3 | `C CLAUDE.md '^\| Phase 2: ピッチ編集 \|.*発音検出'`、`C CLAUDE.md '^\| Phase 3: タイミング編集 \|.*発音位置の表示と修正'`、`C CLAUDE.md '発音位置の解析'`、`C CLAUDE.md '^現在の Phase：1$'` | 順に 1、1、0、1 | D2 |
| V4 | `C docs/tech-spec.md '^### 時間と音高の型$'`、`C docs/tech-spec.md 'src: SourceRange'` | 順に 1、1 | D3、D4 |
| V5 | `C docs/tech-spec.md 'クリップ'`、`C docs/tech-spec.md 'SampleRange'` | 順に 0、0 | D5 |
| V6 | `'SourceFrame','SourceRange','TrackFrame','FrameCount','FrameOffset','Seconds','Cents','TrackTimebase','Phrase','TimingLayers','TimeAxis','LaneAxis','PitchAxis','PitchEditor','SelectionState' \| ForEach-Object { "$_ $(C docs/tech-spec.md $_)" }` | どの行の数も 1 以上 | D4、D6、D9 |
| V7 | `C docs/tech-spec.md 'cache/'`、`C docs/tech-spec.md 'analysis\\'` | 順に 0、2 以上 | D7 |
| V8 | `C docs/tech-spec.md '次のセグメント境界'`、`C docs/tech-spec.md 'anyhow で集約'` | 順に 0、0 | D8 |
| V9 | `C docs/tech-spec.md 'rayon'`、`C docs/tech-spec.md 'LRU'`、`C docs/tech-spec.md 'のりしろの内側'` | 順に 2 以上、1 以上、2 以上 | D8 |
| V10 | `'0005','0009','0014','0015','0017','0018','0019','0020','0021','0022','0023' \| ForEach-Object { "$_ $(C docs/tech-spec.md "\(adr/$_-")" }` | どの行の数も 1 以上 | D10、D11 |
| V11 | `17..23 \| ForEach-Object { $f = @(Get-ChildItem "docs/adr/00$_-*.md"); "$_ $($f.Count) $(C $f[0].FullName '^- 対象クレート: なし$') $(C $f[0].FullName '^## (背景\|選択肢\|決定\|理由\|影響と扱い)$')" }`、`C docs/adr/0014-track-offset.md '0017-'`、`git diff origin/main...HEAD --numstat -- docs/adr/0014-track-offset.md` | 7 行とも `<番号> 1 1 5`。 0014 は 1 以上。 numstat の削除の数 (2 列目) が 0 | D11 |
| V12 | `C docs/glossary.md '^\| クリップ \|'`、`'SourceFrame','SourceRange','TrackFrame','FrameCount','FrameOffset','Seconds','TrackTimebase','Phrase','TimingLayers','TimeAxis','LaneAxis','PitchAxis','PitchEditor','SelectionState' \| ForEach-Object { "$_ $(C docs/glossary.md ('^\\|.*`' + $_ + '`'))" }`、`C docs/glossary.md '^\| ビューポート \|'`、`C docs/glossary.md '^\|.*``SelectionState``.*``selection``'`、`C docs/glossary.md '^\|.*``Cents``.*f64'`、`C docs/glossary.md '^\|.*``analysis``'` | `クリップ` は 0。 名前の行はどれも 1 以上。 `ビューポート` は 0。 残りの 3 つは 1 以上 | D12 |
| V13 | `pwsh scripts/check-adr.ps1 \| Select-Object -Last 1` | `True` | D13 |
| V14 | `git diff --name-only origin/main...HEAD` | 出力の行が `CLAUDE.md`、`docs/tech-spec.md`、`docs/glossary.md`、`docs/adr/` 配下、`docs/superpowers/plans/2026-12-11-phase2-design-docs.md`、`docs/thoughts/` 配下だけ | D14 |

D1〜D12 の「節ごとに書いてある」ことは、コマンドでは節の範囲まで確かめないため、タスクレビューで f012 の `## 検証項目` を 1 項目ずつ目視で確かめる。

---

### Task 1: 文書の書き換えと ADR

**Files:**
- Create: `docs/adr/0017-one-source-per-track-and-time-types.md`、`docs/adr/0018-phrase-structural-sharing.md`、`docs/adr/0019-analysis-storage-and-cache.md`、`docs/adr/0020-segment-list-and-live-switch.md`、`docs/adr/0021-onset-detection-and-timing-layers.md`、`docs/adr/0022-phase1-changes-from-tech-spec.md`、`docs/adr/0023-pitch-editor-layout-and-axes.md`
- Modify: `docs/adr/0014-track-offset.md` (末尾に追記)、`docs/tech-spec.md`、`docs/glossary.md`、`CLAUDE.md`

**Interfaces:**
- Consumes: f012 の `## 実装範囲` の表、design doc の `## 設計` と `## 検討した代替案`、既存の ADR 0005・0009・0014・0015
- Produces: なし (後続の f013〜f018 は、ここで glossary に加えた名前を使う)

- [ ] **Step 1: 検証コマンドが今は失敗することを確かめる (RED)**

`## 検証コマンド` の V1〜V12 を実行し、書き換え前は期待値を満たさないものがあること (例: V4 が `0`、V5 が 1 以上、V11 がファイルなしで失敗) を確かめる。 V13 は書き換え前から `True` である (結果が変わらないことを確かめる項目)。 出力を完了報告に貼る。

- [ ] **Step 2: ADR 0017〜0023 を書き、ADR 0014 に追記する**

f012 の `### ADR` の表の「tech-spec の記述」を `## 背景`、「変更後」を `## 決定` の中心に置く。 `## 選択肢` と `## 理由` は design doc の `## 設計` の該当節と `## 検討した代替案` から書く。 `## 影響と扱い` には、実装する Phase と feature (分かる範囲)、保存形式や既存のコードへの影響を書く。

| ファイル | 題 | design doc の節 |
| --- | --- | --- |
| 0017 | 1 トラック = 1 音源とし、時間と音高の型を分ける | `### 時間と音高の型`、`### Clip を作らない` |
| 0018 | 音符列をフレーズ単位の塊で構造共有し、編集履歴の重複除去も同じ単位にする | `### 音符列の構造共有と編集履歴` |
| 0019 | 音の生成が依存する解析結果をプロジェクトに保存し、キャッシュは作り直せるものに限る | `### 解析結果の保存` |
| 0020 | 再生用スナップショットをセグメントの列にし、再生中の編集はクロスフェードで切り替える | `### 再生用スナップショットとセグメント`、`### 再生中の編集の切り替えとレンダリング` |
| 0021 | 発音検出を Phase 2 に前倒しし、タイミングの層を Phase 2 で型と保存形式に入れる | `### 発音検出の前倒し`、`### タイミングの層` |
| 0022 | Phase 1 で tech-spec から変えた点 (表示設定、ソースの登録簿、anyhow、rayon) | design doc の `## 背景` と Phase 1 のコード |
| 0023 | ピッチ編集エリアを中央領域の下側に置き、座標変換を横軸と縦軸に分ける | `### ピッチ編集エリアと選択状態` |

ADR 0014 は既存の行を 1 行も変えず、末尾に `## 追記 (2026-12-11)` の節を足し、時間マップがクリップごとではなくトラックごとになったことと、ADR 0017 へのリンクを書く。

- [ ] **Step 3: tech-spec.md を書き換える**

f012 の `### tech-spec.md の書き換え` の表を上から 1 行ずつ反映する。 節の順番は今のままとし、`### 時間と音高の型` は `### 音符（Note）` の次 (`### 時間マップ（TimeMap）` の前) に置く。 決めること:

- `### 音符（Note）` のコードブロックの `src: SampleRange` を `src: SourceRange` にし、コードブロックの後の箇条に、タイミングの層とフレーズの塊を書く
- `### 時間と音高の型` には、design doc の同名の節の表 (型、中身、意味、使うもの) を 8 つの型すべて載せ、その下に、元音源時刻と出力時刻を別の型にすること、`TrackTimebase` と丸めの規則 (最も近い整数、半分は 0 から遠い方)、出力デバイスのレートのフレーム番号の扱いを箇条で書く
- 「クリップ」の語は tech-spec から消す (`Clip` を作らないことは `` `Clip` `` と書く)
- プロジェクトの中のキャッシュのフォルダの記述 (`cache/`) を消し、`analysis\` とアプリ全体のキャッシュのフォルダ (`%LOCALAPPDATA%\Utattemix\cache\`) の区分に書き換える
- `## レンダリングとキャッシュ` の 5. は、「レンダリングができ次第、新旧のスナップショットを数ミリ秒だけ同時に鳴らし、新旧で中身が変わったセグメント (のりしろを含む) だけをクロスフェードで切り替える。 新旧で同じ未編集のセグメントは新しい方のサンプルをそのまま出力する」の趣旨を必ず含める
- 各節の末尾か該当の文に、出典の ADR への相対リンク (`[ADR 0017](adr/0017-one-source-per-track-and-time-types.md)` の形) を置く。 0005・0009・0014・0015・0017〜0023 のすべてに 1 回以上リンクする
- `## テスト戦略`・`## 配布`・`## 性能と動作環境の要件` は変えない

- [ ] **Step 4: glossary.md を書き換える**

f012 の `### glossary.md の書き換え` の表のとおり。 決めること:

- `Clip` の行 (`| クリップ | ...`) を削除する
- `## 時間とテンポ` に、7 つの型の行を「元音源時刻」「出力時刻」の行の次に加える。 「元音源時刻」のコード上の名前は `` `source time`、`SourceFrame` ``、「出力時刻」は `` `output time`、`TrackFrame`、`Seconds` `` とする
- 「ビューポート」の行を、横軸 (`TimeAxis`)、レーンの縦軸 (`LaneAxis`)、音高軸 (`PitchAxis`) の 3 行に置き換え、同じ区分に ピッチ編集エリア (`PitchEditor`) と 選択状態 (`SelectionState`) の行を加える。 `SelectionState` の意味に「補正の部分適用 (`selection`) とは別のもの」と書く
- `## 音高` の `Cents` の意味に「`f64` を包んだ型」を加え、`Note` の行の次に フレーズ (`Phrase`) を加える
- `## 補正` の「解析値・自動補正値・手動値」の行の次に タイミングの層 (`TimingLayers`) を加える
- `## プロジェクト` に 解析結果のファイル (`analysis`) の行を加える
- 拡大率 (`pixels_per_second`) など、ほかの行は変えない

- [ ] **Step 5: CLAUDE.md の Phase 表を書き換える**

- Phase 2 の行: `ピッチ解析 (音符分割に使う発音検出を含む)、ピッチカーブと音符の表示、音高変更、分割・結合、ピッチカーブ編集`
- Phase 3 の行: `BPM・拍の解析、発音位置の表示と修正、開始位置と長さの変更、時間伸縮、拍へのクオンタイズ、WAV書き出し`

- [ ] **Step 6: 検証コマンドがすべて期待値を満たすことを確かめる (GREEN)**

V1〜V13 を実行し、すべて期待値を満たすこと。 出力を完了報告に貼る。 あわせて `git diff --stat` で、変更が Files のファイルだけであることを確かめる。

- [ ] **Step 7: コミット**

```powershell
git add CLAUDE.md docs/tech-spec.md docs/glossary.md docs/adr
git commit -m "docs: Phase 2 準備の設計を tech-spec・glossary・CLAUDE.md と ADR に反映する"
```

コミットの後に V14 を実行し、出力を完了報告に貼る。
