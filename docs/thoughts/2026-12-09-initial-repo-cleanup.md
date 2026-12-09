# 公開リポジトリ作成前の規約ファイルの整理

- 日付: 2026-12-09
- 対象: `docs/rules/`、`.claude/agents/`、初回コミット

## 状況

規約ファイル一式を別プロジェクト (Godot 製ゲーム wizclone) から流用しており、Godot / GUT / gdlint 前提の記述と、個人環境のパスを含む wizclone 専用の規約が残っていた。

## 選択肢

1. wizclone 専用の規約 4 件 (`deployment.md`、`files-and-directories.md`、`requirements.md`、`rules/tech-stack.md`) の扱い
   - 削除する / push から除外だけする / そのまま push する
2. ワークフロー規約とエージェント定義の Godot 前提の記述の扱い
   - そのまま push して Issue と PR で直す / 初回コミット前に直す

## 選んだもの

1. 削除する
2. 初回コミット前に直す

## 理由

- 4 件は本アプリと無関係で、個人環境のパスを含み、公開リポジトリに載せられない。
- 規約の変更は Issue と PR を通すのが原則 (CLAUDE.md の原則 6) だが、リポジトリ作成前で Issue を作れないため、ユーザーの判断により初回コミットに含めた。
- 完了検証のコマンドは `cargo fmt` / `cargo clippy` / `cargo test` / `cargo deny` とした。 `.github/workflows/ci.yml` は未作成のため、導入までは CI 通過の確認をローカルの検査で代える旨を規約に書いた。
