# f043 監査で見つかった文書の事実の誤りを直す Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 計画書 2 件、`README.md`、`docs/tech-stack.md`、`docs/tech-spec.md`、`docs/glossary.md` の事実の誤りを、feature doc が定める箇所だけ直す。

**Architecture:** 文書だけの変更で、コードとアプリの挙動は変えない。 変更後の文面は本計画がすべて literal で定め、実装者はそのとおりに置き換える。 検証は `git grep` と `git diff --numstat` の出力を、本計画に書いた literal の期待値と比べて行う。

**Tech Stack:** Markdown、git。

**Spec:** [docs/superpowers/specs/2026-12-12-f043-doc-fact-fixes.md](../specs/2026-12-12-f043-doc-fact-fixes.md) (feature doc)、[docs/superpowers/specs/2026-12-12-doc-audit-fixes-design.md](../specs/2026-12-12-doc-audit-fixes-design.md) (design doc)。 Issue: #94。

## Global Constraints

- 変更してよいのは 6 ファイル (`docs/superpowers/plans/2026-12-12-edge-drift.md`、`docs/superpowers/plans/2026-12-12-tuning-offset.md`、`README.md`、`docs/tech-stack.md`、`docs/tech-spec.md`、`docs/glossary.md`) の、Task 1 が定める行だけである
- `crates/`、`deny.toml`、`Cargo.toml`、`Cargo.lock`、CI の設定、`CLAUDE.md`、`docs/adr/`、`docs/superpowers/specs/`、既存の判断記録、上の 2 件のほかの既存の計画書は変えない
- git が追跡するどのファイルにも、ドライブ文字から始まるユーザーのホームのフォルダの下の絶対パスを書かない。 スクラッチのフォルダは「スクラッチのフォルダ」と書く。 コミットメッセージと報告にも、個人のユーザー名を書かない
- git の履歴は書き換えない
- 置き換える行のほかは、空白と改行を含めて 1 文字も変えない。 行末の空白を足さない。 ファイルの改行コードを変えない
- コミットメッセージは `docs: <日本語の要約>` の形にする

## 実装計画で決めたこと

feature doc の `## 実装計画で決めること` の 5 項目に、次のとおり答える。

| 項目 | 決めたこと |
| --- | --- |
| rfd と windows-sys の行の位置と「補足・リスク」の文面 | 主要ライブラリの表の「エラー処理・ログ」の行の直後、「テスト」の行の直前に、rfd、windows-sys の順で置く。 アプリの本体が使うライブラリの並びの最後に当たり、テスト以降の開発用のツールの行と分かれるためである。 文面は Step 4 のとおり |
| 「個別に判断」の行の「扱い」の文面 | 既存の文を残し、その後に許可済みの 3 つと出典の ADR へのリンクを 1 文で足す。 文面は Step 4 のとおり。 `docs/tech-stack.md` は `docs/` の直下にあるため、リンクは `adr/<ファイル名>` と書く |
| `SelectionState` の注記の文面と組み込み方 | 既存の文は変えず、その後に別の 2 文を足す。 文面は Step 5 と Step 6 のとおり。 括弧と句点の後の空白は、それぞれの文書の既存の書き方 (tech-spec は全角の括弧で句点の後に空白なし、glossary は半角の括弧で句点の後に半角の空白) に合わせる |
| glossary の 2 行の意味の欄の文面 | Step 6 のとおり |
| V1〜V12 を確かめる手段 | Step 1 と Step 7 のコマンドと期待値で確かめる。 コマンドで確かめられない「ほかの行が変更前と同じ」は、`git diff --numstat` の行数と、レビューでの diff の目視で確かめる。 V1 の検索パターンは `[A-Za-z]:[\\/]+Users[\\/]` とし、ユーザー名を含めない |

## Review Focus

- 新しく作る実装計画 (本ファイル) と、実装者の報告・コミットメッセージに、絶対パスや個人のユーザー名が入っていないこと (V1 は本ファイルも対象にする)
- 表の行を置き換えた後も、列の数 (`|` の数) が同じ表のほかの行と一致すること (README は 3 列、tech-stack は 3 列、glossary は 3 列)
- `docs/tech-stack.md` に足した ADR へのリンクの先のファイルが実在すること (`docs/adr/0001-gui-eframe-egui.md`、`docs/adr/0010-engine-realtime.md`)
- 置き換えた行のほかに、行末の空白や改行コードの差分が出ていないこと (`git diff --numstat` の行数が期待値と一致すること)
- glossary と tech-spec に書いたコード上の名前 (`PcmMap`、`tick_interval`、`tick_label`、`visible_ticks`、`VoxApp` の `selected_track`、`TimelineState` の `selection`) が `crates/` に実在すること

---

### Task 1: 6 ファイルの事実の誤りを直す

**Files:**
- Modify: `docs/superpowers/plans/2026-12-12-edge-drift.md` (Task 2 の `**Files:**` の 1 行)
- Modify: `docs/superpowers/plans/2026-12-12-tuning-offset.md` (Task 2 の `**Files:**` の 1 行)
- Modify: `README.md` (3 行)
- Modify: `docs/tech-stack.md` (3 行の置き換えと 2 行の追加)
- Modify: `docs/tech-spec.md` (1 行)
- Modify: `docs/glossary.md` (3 行)

文書だけのタスクで、`cargo test` の対象になるコードはない。 テストに当たるのは Step 1 と Step 7 の検証コマンドである。 Step 1 で変更前の出力 (RED) を確かめてから編集し、Step 7 で変更後の出力 (GREEN) を確かめる。 コマンドは 1 つずつ実行し、`&&` や `|` でつながない。

- [ ] **Step 1: 変更前の検証コマンドの出力を確かめる (RED)**

次のコマンドを実行し、出力が期待値のとおりであることを確かめる。 期待値と違う場合は、編集に進まず報告する。

| コマンド | 変更前の期待値 |
| --- | --- |
| `git grep -cIE '[A-Za-z]:[\\/]+Users[\\/]'` | 2 行。 `docs/superpowers/plans/2026-12-12-edge-drift.md:1` と `docs/superpowers/plans/2026-12-12-tuning-offset.md:1` |
| `git grep -c 'anyhow' -- docs/tech-stack.md` | `docs/tech-stack.md:1` |
| `git grep -c '解析キャッシュ' -- docs/tech-stack.md` | `docs/tech-stack.md:1` |
| `git grep -cE 'SourceCache\|TimeRuler' -- docs/glossary.md` | `docs/glossary.md:2` |
| `git grep -c 'OFL-1.1' -- docs/tech-stack.md` | 出力なし (exit 1) |
| `git grep -cE '^[\|] (ファイル選択ダイアログ\|Windows API の呼び出し) [\|]' -- docs/tech-stack.md` | 出力なし (exit 1) |
| `git grep -c 'round 3' -- docs/glossary.md` | 出力なし (exit 1) |

表の中の `\|` は Markdown の表のためのエスケープで、実行するときは `|` と書く。

- [ ] **Step 2: 計画書 2 件の `**Files:**` の行を置き換える**

`docs/superpowers/plans/2026-12-12-edge-drift.md` の、`**Files:** リポジトリのファイルは変えない。` で始まる行の全体を、次の行に置き換える。

```text
**Files:** リポジトリのファイルは変えない。 測るコードはスクラッチのフォルダの `edgedrift-measure/` に置く。
```

`docs/superpowers/plans/2026-12-12-tuning-offset.md` の、`**Files:** リポジトリのファイルは変えない。` で始まる行の全体を、次の行に置き換える。

```text
**Files:** リポジトリのファイルは変えない。 測るコードはスクラッチのフォルダの `tuning-measure/` に置く。
```

- [ ] **Step 3: `README.md` の 3 行を置き換える**

`> **開発状況**：` で始まる行の全体を、次の行に置き換える。

```text
> **開発状況**：Phase 2（ピッチ編集）の開発中です。Phase 1 の機能（音源の読み込み、波形表示、カラオケとボーカルの同時再生、プロジェクト保存、Undo/Redo）と、Phase 2 のうちボーカルのピッチ解析、音符への自動分割、ピッチカーブと音符の表示が使えます。音符の編集、自動補正、WAV書き出しはまだ使えません。
```

`## ロードマップ` の表の 2 行を、次の 2 行に置き換える (「状況」のセルだけが変わる)。

```text
| Phase 1 基盤 | 読み込み、波形表示、カラオケとボーカルの同時再生、プロジェクト保存、Undo/Redo | 完了 |
| Phase 2 ピッチ編集 | ピッチ解析、音符の表示と編集 | 開発中 |
```

- [ ] **Step 4: `docs/tech-stack.md` を直す**

主要ライブラリの表の「シリアライズ」の行を、次の行に置き換える。

```text
| シリアライズ | serde + serde_json（編集データ）、独自の単純なバイナリ形式（解析結果のファイル） | 汎用バイナリ形式のクレートを使う場合は保守状況を確認する |
```

主要ライブラリの表の「エラー処理・ログ」の行を、次の 3 行に置き換える (1 行目が置き換え、2 行目と 3 行目が追加)。

```text
| エラー処理・ログ | thiserror、tracing、tracing-subscriber | |
| ファイル選択ダイアログ | rfd | 音声ファイル、プロジェクトの保存先、開くプロジェクトのフォルダを選ぶ、OS のネイティブのダイアログ |
| Windows API の呼び出し | windows-sys | ローカル時刻の UTC からの時差の取得 |
```

「ライセンス」の表の「個別に判断」の行を、次の行に置き換える。

```text
| 個別に判断 | MPL-2.0、LGPL、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause | 採用前に ADR で、配布形態と義務を整理してから決める。OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause は ADR で許可した（OFL-1.1 と Ubuntu-font-1.0 は [ADR 0001](adr/0001-gui-eframe-egui.md)、BSD-1-Clause は [ADR 0010](adr/0010-engine-realtime.md)） |
```

- [ ] **Step 5: `docs/tech-spec.md` の `SelectionState` の箇条に注記を足す**

`- 選択状態（`SelectionState`：` で始まる行の全体を、次の行に置き換える (既存の 2 文は変えず、後ろに 2 文を足す)。

```text
- 選択状態（`SelectionState`：選んだトラック、時間の範囲、選んだ音符）は、ドキュメントの外の1つの値として vox-app が持ち、Undo/Redo の対象にしない。補正の部分適用（`selection`）とは別のものである。1つの型（`SelectionState`）にまとめるのは Phase 2 の round 3 である。現在は、選んだトラック（`VoxApp` のフィールド `VoxApp::selected_track`。`crates/vox-app/src/app.rs`）と時間の範囲（`TimelineState::selection`）を別々に持つ。
```

`- 表示の対象（`vocal_editor_target`）は、` で始まる行は変えない。

- [ ] **Step 6: `docs/glossary.md` の 3 行を置き換える**

`| 選択状態 |` で始まる行の全体を、次の行に置き換える。

```text
| 選択状態 | `SelectionState` | 選んだトラック、時間の範囲 (`TimeSelection`)、選んだ音符。 vox-app がドキュメントの外の 1 つの値として持ち、Undo/Redo の対象にしない。 補正の部分適用 (`selection`) とは別のもの。 1 つの型 (`SelectionState`) にまとめるのは Phase 2 の round 3 である。 現在は、選んだトラック (`VoxApp` のフィールド `VoxApp::selected_track`。 `crates/vox-app/src/app.rs`) と時間の範囲 (`TimelineState::selection`) を別々に持つ |
```

`| 時間ルーラー |` で始まる行の全体を、次の行に置き換える。

```text
| 時間ルーラー | `tick_interval`、`tick_label`、`visible_ticks` | タイムラインの上端の、分・秒の目盛り。 型はなく、目盛りの間隔 (`tick_interval`)・ラベル (`tick_label`)・表示する目盛りの一覧 (`visible_ticks`) を vox-app の `ruler.rs` の関数で求め、`timeline.rs` が描く |
```

`| ソースキャッシュ |` で始まる行の全体を、次の行に置き換える。

```text
| ソースキャッシュ | `PcmMap` | デコード済み PCM を置くキャッシュファイル (`.pcm`) の集まり。 アプリ全体のキャッシュのフォルダの `pcm\` に置く。 `PcmMap` は 1 つの `.pcm` をメモリマップした値 (vox-io の `cache.rs`) |
```

`| 先読み |` で始まる行 (「ソースキャッシュ」の語を使う) は変えない。

- [ ] **Step 7: 変更後の検証コマンドの出力を確かめる (GREEN)**

作業ツリーに対して次を実行し、出力が期待値のとおりであることを確かめる。 `git grep` は、追跡しているファイルの作業ツリーの内容を調べる。

| 検証項目 | コマンド | 変更後の期待値 |
| --- | --- | --- |
| V1 | `git grep -nIE '[A-Za-z]:[\\/]+Users[\\/]'` | 出力なし (exit 1) |
| V2 | `git grep -nF '測るコードはスクラッチのフォルダの `edgedrift-measure/` に置く。' -- docs/superpowers/plans/2026-12-12-edge-drift.md` | 1 行。 `**Files:** リポジトリのファイルは変えない。` で始まる行 |
| V2 | `git grep -nF '測るコードはスクラッチのフォルダの `tuning-measure/` に置く。' -- docs/superpowers/plans/2026-12-12-tuning-offset.md` | 1 行。 `**Files:** リポジトリのファイルは変えない。` で始まる行 |
| V3 | `git grep -nF 'Phase 2（ピッチ編集）の開発中です。Phase 1 の機能（音源の読み込み、波形表示、カラオケとボーカルの同時再生、プロジェクト保存、Undo/Redo）と、Phase 2 のうちボーカルのピッチ解析、音符への自動分割、ピッチカーブと音符の表示が使えます。音符の編集、自動補正、WAV書き出しはまだ使えません。' -- README.md` | 1 行。 行番号は 7 |
| V4 | `git grep -nE '^[\|] Phase [1-6] ' -- README.md` | 6 行 (35〜40 行)。 「状況」は順に `完了`、`開発中`、`予定`、`予定`、`予定`、`予定` |
| V6 | `git grep -c 'anyhow' -- docs/tech-stack.md` | 出力なし (exit 1) |
| V6 | `git grep -nF '\| エラー処理・ログ \| thiserror、tracing、tracing-subscriber \| \|' -- docs/tech-stack.md` | 1 行 |
| V7 | `git grep -c '解析キャッシュ' -- docs/tech-stack.md` | 出力なし (exit 1) |
| V7 | `git grep -c '独自の単純なバイナリ形式（解析結果のファイル）' -- docs/tech-stack.md` | `docs/tech-stack.md:1` |
| V8 | `git grep -nE '^[\|] (使ってよい\|個別に判断\|使わない) [\|]' -- docs/tech-stack.md` | 3 行。 「使ってよい」の行の「例」に MIT、Apache-2.0、BSD-2-Clause、BSD-3-Clause、ISC、Zlib、Unicode-3.0。 「個別に判断」の行の「例」に MPL-2.0、OFL-1.1、Ubuntu-font-1.0、BSD-1-Clause と、ADR 0001・ADR 0010 へのリンク。 この 11 個が `deny.toml` の `allow` の 11 個と一致する |
| V9 | `git grep -nE '^[\|] (ファイル選択ダイアログ\|Windows API の呼び出し) [\|]' -- docs/tech-stack.md` | 2 行。 rfd の行と windows-sys の行 |
| V10 | `git grep -c 'round 3' -- docs/glossary.md` | `docs/glossary.md:1` |
| V10 | `git grep -nF '1つの型（`SelectionState`）にまとめるのは Phase 2 の round 3 である。' -- docs/tech-spec.md` | 1 行。 `- 選択状態（` で始まる行 |
| V11 | `git grep -cE 'SourceCache\|TimeRuler' -- docs/glossary.md` | 出力なし (exit 1) |
| V11 | `git grep -nE 'pub struct PcmMap' -- crates/vox-io/src/cache.rs` | 1 行 |
| V11 | `git grep -nE 'pub fn (tick_interval\|tick_label\|visible_ticks)\(' -- crates/vox-app/src/ruler.rs` | 3 行 |
| V5、V12 | `git diff --numstat` | 6 行だけ。 `README.md` が `3 3`、`docs/glossary.md` が `3 3`、`docs/superpowers/plans/2026-12-12-edge-drift.md` が `1 1`、`docs/superpowers/plans/2026-12-12-tuning-offset.md` が `1 1`、`docs/tech-spec.md` が `1 1`、`docs/tech-stack.md` が `5 3` |

表の中の `\|` は Markdown の表のためのエスケープで、実行するときは `|` と書く。 バッククォートを含む検索文字列は、Bash のシングルクォートで囲む。

- [ ] **Step 8: コミットする**

```bash
git add README.md docs/tech-stack.md docs/tech-spec.md docs/glossary.md docs/superpowers/plans/2026-12-12-edge-drift.md docs/superpowers/plans/2026-12-12-tuning-offset.md
git commit -m "docs: 監査で見つかった文書の事実の誤りを直す (#94)"
```

コミットの後に `git status --porcelain` の出力が空であることを確かめる。 プッシュはしない。

### Task 2: 完了検証 (オーケストレーター)

ファイルは変えない。 Task 1 のコミットの後に、オーケストレーターが次を実行する。

- [ ] Step 7 の表のコマンドを、コミット済みの内容に対して実行し直す。 最後の行の `git diff --numstat` は `git diff --numstat origin/main...HEAD` に替え、期待値は Step 7 の 6 行に本ファイルの 1 行を加えた 7 行とする
- [ ] V12: `git diff --name-only origin/main...HEAD` の出力が、6 ファイルと `docs/superpowers/plans/2026-12-12-doc-fact-fixes.md` (と、判断記録を書いた場合は `docs/thoughts/` の新しいファイル) だけである
- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo deny check licenses` がすべて通る
