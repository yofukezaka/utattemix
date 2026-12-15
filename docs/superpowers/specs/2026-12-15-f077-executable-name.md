# f077: 実行ファイル名を utattemix.exe にする (feature doc)

- 日付: 2026-12-15
- design doc: [2026-12-15-phase2-usability-feedback-design.md](2026-12-15-phase2-usability-feedback-design.md)
- 対象クレート: vox-app (`Cargo.toml`)、vox-core (ログの絞り込み `crates/vox-core/src/logging.rs`)
- 依存: なし

## 目的

ビルドしてできるアプリの実行ファイルの名前を、クレート名から付く `vox-app.exe` から、アプリの名前の `utattemix.exe` にする。 クレート名 `vox-app` は変えない。 名前を変えても、vox-app のログがこれまでどおりファイルに書かれるようにする。

## 割り当てた合意要件

「テスト対象」は、要件レビューゲートの観点 7 の (a) の対象かどうかを示す。 合意要件の文面は design doc の `## 合意要件` を正とする。

| 合意要件 | 本 doc の節 | テスト対象 | 検証項目 |
| --- | --- | --- | --- |
| 17. 実行ファイル名を `utattemix.exe` にする。 クレート名 `vox-app` は変えない | `### 実行ファイルの名前`、`### ログの絞り込み` | 対象 | E1、E2、E3、G1、R1 |

## 実装範囲

### 実行ファイルの名前

- `crates/vox-app/Cargo.toml` に、名前を `utattemix`、入口を `src/main.rs` とする bin のターゲットを 1 つだけ置く (`[[bin]]` の節)。 今は `[[bin]]` の節がなく、Cargo がパッケージ名から `vox-app` の bin を作っている。 vox-app にはライブラリのターゲットがない (`[lib]` の節も `src/lib.rs` もない)
- パッケージ名 (`[package]` の `name = "vox-app"`)、ほかのクレートの名前と依存は変えない
- bin のターゲットが 1 つなので、`cargo run -p vox-app` は `--bin` を付けずに `utattemix` を起動する。 [CLAUDE.md](../../../CLAUDE.md) の開発コマンド、[README.md](../../../README.md) の `cargo build --release -p vox-app`・`cargo run --release -p vox-app`、CI (`.github/workflows/ci.yml`) のコマンドは書き換えずにそのまま使える
- ウィンドウの題 (`APP_TITLE`、`Utattemix`) は変えない

### ログの絞り込み

- vox-app のモジュールは bin のターゲットのクレートなので、tracing の出来事の既定のターゲット (モジュールのパス) の先頭は、bin のターゲットの名前になる。 名前を `utattemix` にすると、vox-app のログ (`crates/vox-app/src/startup.rs` 42・47 行の起動と終了、`crates/vox-app/src/error_window.rs` 19 行のエラーの表示) のターゲットは `vox_app::...` から `utattemix::...` に変わる
- ログの購読者は、ターゲットが `vox_core` と `vox_app` で始まる INFO 以上の出来事だけを書く (`crates/vox-core/src/logging.rs` 280〜283 行の `Targets`)。 既定のターゲットが `module_path!()` であることと、`Targets` が前方一致で絞ることの出典は、design doc の `### 外部クレートの裏取り` (tracing 0.1.44、tracing-core 0.1.36、tracing-subscriber 0.3.23) とする。 このままでは vox-app のログが書かれなくなる
- vox-core の `Targets` に、ターゲット `utattemix` を INFO 以上で加える。 vox-app のテストの中の出来事 (`crates/vox-app/src/app_tests/logging.rs` 67 行など) も同じターゲットになるので、テストを変えずに書かれる。 vox-app の各出来事に `target:` を明示する案は、テストの中の出来事にも書き足す必要があり、今後足すログでも書き忘れが起きるので採らない
- `vox_app` のターゲットは `Targets` に残す。 vox-core のログのテスト (`crates/vox-core/src/logging_tests.rs` 764〜777 行) が `target: "vox_app::startup"` の出来事で絞り込みを確かめており、消すとそのテストの期待値が変わるため (R1)
- ログのファイルの行に出るターゲットの文字列は `utattemix::...` になる。 ログの置き場所・ファイル名・上限は変えない

### 文書

- [docs/tech-spec.md](../../tech-spec.md) のクレート構成の vox-app の行に、実行ファイルの名前が `utattemix.exe` であることを書く。 ログの記述 (393 行の近く) に、vox-app の出来事のターゲットが `utattemix` で始まり、絞り込みに `utattemix` を加えていることを書く
- [ADR 0024](../../adr/0024-core-tracing.md) の 17・39・50 行の `vox_core` と `vox_app` の絞り込みの記述に、`utattemix` を加える (vox-app の出来事のターゲットが `utattemix` で始まること)
- README.md に実行ファイルの場所 (`target/release/utattemix.exe`) を書くかは、実装計画で決める (書かなくても README のコマンドは正しいままである)

## 検証項目

| ID | 確かめること | 境界の位置 | 対応する合意要件 |
| --- | --- | --- | --- |
| E1 | ワークスペースのビルドで、vox-app のパッケージの bin のターゲットが `utattemix` の 1 つだけになり、`vox-app` という名前の bin のターゲットがない (Windows では `utattemix.exe` ができる) | なし | 17 |
| E2 | パッケージ名が `vox-app` のままで、`cargo run -p vox-app`・`cargo test --workspace`・`cargo clippy --workspace --all-targets -- -D warnings` が `--bin` なしで通る | なし | 17 |
| E3 | 起動したウィンドウの題が今と同じ | なし | 17 |
| G1 | 起動・終了・エラーの表示のログが、ログのファイルに書かれる。 依存 (winit など) の出来事は書かれない | vox-app の出来事と依存の出来事 | 17 |
| D1 | tech-spec.md と ADR 0024 が `### 文書` のとおりに改められている | なし | 17 |
| R1 | 既存のテスト (ログのテスト `crates/vox-app/src/app_tests/logging.rs`、vox-core のログのテスト `crates/vox-core/src/logging_tests.rs` を含む) が期待値 (literal) を変えずに成功する | なし | 17 |

## 受け入れ条件

1. `## 検証項目` の E1〜E3、G1、D1、R1 をすべて満たす

## 実装計画で決めること

- E1 を確かめる手段 (`cargo metadata` の出力の bin のターゲットを調べる検証コマンドか、ビルドしてできたファイルを見るか) とその期待値
- README.md に実行ファイルの場所を書くか
- 各検証項目を確かめる手段 (`cargo test` か検証コマンドか)、その期待値

## 範囲外

- クレート名・パッケージ名の変更
- インストーラーやアイコンなど、配布の形の変更
