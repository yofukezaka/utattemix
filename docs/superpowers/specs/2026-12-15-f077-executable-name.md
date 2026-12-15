# f077: 実行ファイル名を utattemix.exe にする (feature doc)

- 日付: 2026-12-15
- design doc: [2026-12-15-phase2-usability-feedback-design.md](2026-12-15-phase2-usability-feedback-design.md)
- 対象クレート: vox-app (`Cargo.toml` だけ)
- 依存: なし

## 目的

ビルドしてできるアプリの実行ファイルの名前を、クレート名から付く `vox-app.exe` から、アプリの名前の `utattemix.exe` にする。 クレート名 `vox-app` は変えない。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 17. 実行ファイル名を `utattemix.exe` にする。 クレート名 `vox-app` は変えない | `### 実行ファイルの名前` | 対象 | E1、E2、E3 |

## 実装範囲

### 実行ファイルの名前

- `crates/vox-app/Cargo.toml` に、名前を `utattemix`、入口を `src/main.rs` とする bin のターゲットを 1 つだけ置く (`[[bin]]` の節)。 今は `[[bin]]` の節がなく、Cargo がパッケージ名から `vox-app` の bin を作っている
- パッケージ名 (`[package]` の `name = "vox-app"`)、ライブラリのターゲット、ほかのクレートの名前と依存は変えない
- bin のターゲットが 1 つなので、`cargo run -p vox-app` は `--bin` を付けずに `utattemix` を起動する。 [CLAUDE.md](../../../CLAUDE.md) の開発コマンド、[README.md](../../../README.md) の `cargo build --release -p vox-app`・`cargo run --release -p vox-app`、CI (`.github/workflows/ci.yml`) のコマンドは書き換えずにそのまま使える
- ウィンドウの題 (`APP_TITLE`、`Utattemix`) は変えない

### 文書

- [docs/tech-spec.md](../../tech-spec.md) のクレート構成の vox-app の行に、実行ファイルの名前が `utattemix.exe` であることを書く
- README.md に実行ファイルの場所 (`target/release/utattemix.exe`) を書くかは、実装計画で決める (書かなくても README のコマンドは正しいままである)

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| E1 | ワークスペースのビルドで、vox-app のパッケージの bin のターゲットが `utattemix` の 1 つだけになり、`vox-app` という名前の bin のターゲットがない (Windows では `utattemix.exe` ができる) | なし | 17 |
| E2 | パッケージ名が `vox-app` のままで、`cargo run -p vox-app`・`cargo test --workspace`・`cargo clippy --workspace --all-targets -- -D warnings` が `--bin` なしで通る | なし | 17 |
| E3 | 起動したウィンドウの題が今と同じ | なし | 17 |
| D1 | tech-spec.md が `### 文書` のとおりに改められている | なし | 17 |

## 受け入れ条件

1. `## 検証項目` の E1〜E3、D1 をすべて満たす

## 実装計画で決めること

- E1 を確かめる手段 (`cargo metadata` の出力の bin のターゲットを調べる検証コマンドか、ビルドしてできたファイルを見るか) とその期待値
- README.md に実行ファイルの場所を書くか
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値

## 範囲外

- クレート名・パッケージ名の変更
- インストーラーやアイコンなど、配布の形の変更
