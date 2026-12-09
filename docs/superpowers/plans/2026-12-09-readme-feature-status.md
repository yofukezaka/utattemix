# README の Phase 4 以降の機能に提供予定の Phase を明記する 実装計画

- Issue: [#1](https://github.com/yofukezaka/utattemix/issues/1)
- feature doc: [2026-12-09-f001-readme-feature-status.md](../specs/2026-12-09-f001-readme-feature-status.md)
- design doc: [2026-12-09-readme-feature-status-design.md](../specs/2026-12-09-readme-feature-status-design.md)

## 目的

README.md の `## 特徴` のうち Phase 4 以降の機能を含む 4 項目に、提供予定の Phase の表記 `（Phase N で提供予定）` を加える。 それ以外の行と、README.md 以外のファイルは変えない。

## 前提

- Cargo ワークスペースはまだ無く、`cargo test` で検証できる項目は無い。 feature doc の `## 検証コマンド` (T1〜T6) と `## 境界の確認` (B0〜B14) をテストとする
- 検証コマンドは PowerShell 7 で、worktree のルートを現在のディレクトリにして実行する

## 対象ファイル

- 変更: `README.md` の 12〜15 行目 (`## 特徴` の「オリジナルとの比較」「2種類のタイミング補正」「オリジナル基準のピッチ補正」「MIX」の行)

## タスク

### Task 1: `## 特徴` の 4 項目に Phase の表記を加える

- [ ] Step 1 (RED): feature doc の前処理を実行してから T2 を実行し、変更前の README.md で `False` が 4 行出ることを確かめる。 出力をそのまま記録する
- [ ] Step 2: feature doc の `### Phase の表記を追記する 4 項目` の表どおりに README.md を書き換える
  - `- **オリジナルとの比較**：` の行の末尾に `（Phase 4 で提供予定）`
  - `- **2種類のタイミング補正**：` の行の語句 `オリジナルの歌い方に寄せる補正` の直後に `（Phase 5 で提供予定）`
  - `- **オリジナル基準のピッチ補正**：` の行の末尾に `（Phase 5 で提供予定）`
  - `- **MIX**：` の行の末尾に `（Phase 6 で提供予定）`
  - 改行コード (LF) と末尾の改行、ほかの行は変えない
- [ ] Step 3 (GREEN): 前処理を実行し直してから T1、T2、T4、T5 を実行し、feature doc の期待値 (T1 は `True` が 2 行、T2 は `True` が 4 行、T4 は `True`、T5 は `True`) を確かめる
- [ ] Step 4: README.md だけをコミットする
- [ ] Step 5: コミットの後に T3 (`True`) と T6 (`4	4	README.md`) を実行して確かめる
- [ ] Step 6: `## 境界の確認` の B0〜B14 を実行し、表の期待値を確かめる

## 完了条件

- Issue #1 の `## 受け入れ条件` のすべての項目を満たす
